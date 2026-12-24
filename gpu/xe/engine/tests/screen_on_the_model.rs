//! The planes on the model of the chip (`gpu/xe/model`), which others wrote
//! from the same manuals without reading this driver. What the pipe shows is
//! looked at, and the model tells every write that breaks a rule.

use opos_xe::{Frames, GlobalTable, Mmio, Planes};
use opos_xe_model::Model;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const ROCKET_LAKE: u32 = 0x4C8A;
const PAGE: u64 = 4096;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;
const STRIDE: u32 = WIDTH * 4;

/// Memory without a chip, and a clock.
#[derive(Default)]
struct Memory {
    pages: Mutex<HashMap<u64, Box<[u64; 512]>>>,
    clock: AtomicU64,
}

impl Frames for Memory {
    fn take(&self) -> Option<u64> {
        let mut pages = self.pages.lock().unwrap();
        let frame = 0x1_0000_0000 + pages.len() as u64 * PAGE;
        pages.insert(frame, Box::new([0; 512]));
        Some(frame)
    }
    fn give(&self, _: u64) {}
    fn read(&self, address: u64) -> u64 {
        self.pages.lock().unwrap()[&(address & !(PAGE - 1))][(address % PAGE / 8) as usize]
    }
    fn write(&self, address: u64, value: u64) {
        self.pages.lock().unwrap().get_mut(&(address & !(PAGE - 1))).unwrap()[(address % PAGE / 8) as usize] = value;
    }
    fn flush(&self, _: u64, _: u64) {}
    fn now(&self) -> u64 {
        self.clock.load(Ordering::Relaxed)
    }
}

/// A PC with one screen that the firmware lit. Each look at a register takes
/// a while, as it does on a chip.
struct Pc {
    memory: Arc<Memory>,
    model: Arc<Model>,
    writes: Mutex<Vec<u32>>,
}

impl Pc {
    fn new() -> Arc<Pc> {
        let memory = Arc::new(Memory::default());
        let model = Model::new(memory.clone(), ROCKET_LAKE, Some((WIDTH, HEIGHT)));
        Arc::new(Pc { memory, model, writes: Mutex::default() })
    }

    fn planes(self: &Arc<Pc>) -> (Planes, Arc<GlobalTable>) {
        let table = GlobalTable::over(self.clone());
        (Planes::find(self.clone(), table.clone()).unwrap(), table)
    }

    /// So many microseconds pass.
    fn pass(&self, us: u64) {
        self.memory.clock.fetch_add(us * 10, Ordering::Relaxed);
        self.model.step(us * 10, &mut |_| {});
    }

    /// Until the screen shows what was asked for: within two frames.
    fn wait(&self, p: &Planes) {
        for _ in 0..40 {
            if p.flipped() {
                return;
            }
            self.pass(1000);
        }
        panic!("no flip in 40 ms");
    }

    /// A picture of one colour in new memory, mapped for the screen.
    fn picture(&self, table: &GlobalTable, stride: u32, height: u32, colour: u32) -> u32 {
        let pages = (u64::from(stride) * u64::from(height)).div_ceil(PAGE);
        let frames: Vec<u64> = (0..pages).map(|_| self.memory.take().unwrap()).collect();
        for frame in &frames {
            for at in (0..PAGE).step_by(8) {
                self.memory.write(frame + at, u64::from(colour) << 32 | u64::from(colour));
            }
        }
        table.map(&frames, true).unwrap()
    }

    /// No write broke a rule.
    fn no_breach(&self) {
        let breaches = self.model.breaches();
        assert!(breaches.is_empty(), "{breaches:?}");
    }

    /// What the screen shows, without what stands for alpha.
    fn colours(&self) -> Vec<u32> {
        let picture = self.model.picture().expect("a lit screen");
        assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
        picture.pixels.into_iter().map(|p| p & 0xFF_FFFF).collect()
    }
}

impl Mmio for Pc {
    fn read(&self, reg: u32) -> u32 {
        self.pass(2);
        self.model.read(reg)
    }
    fn write(&self, reg: u32, value: u32) {
        self.writes.lock().unwrap().push(reg);
        self.model.write(reg, value);
    }
}

#[test]
fn flips_and_back() {
    let pc = Pc::new();
    let before = pc.colours();
    let (p, table) = pc.planes();
    assert_eq!((p.mode().0, p.mode().1), (WIDTH, HEIGHT));
    assert!(p.mode().2.abs_diff(60_000) < 60, "{} mHz", p.mode().2);
    assert!(pc.writes.lock().unwrap().is_empty());
    let red = pc.picture(&table, STRIDE, HEIGHT, 0xFF_0000);
    let green = pc.picture(&table, STRIDE + 256, HEIGHT, 0x00_FF00);
    for (at, stride, colour) in [(red, STRIDE, 0xFF_0000), (green, STRIDE + 256, 0x00_FF00), (red, STRIDE, 0xFF_0000)] {
        p.flip(at, stride, 87);
        assert!(!p.flipped());
        pc.wait(&p);
        assert!(pc.colours().iter().all(|c| *c == colour));
    }
    p.unflip();
    pc.wait(&p);
    assert!(pc.colours() == before);
    pc.no_breach();
}

/// The firmware's picture is where its entries say: who draws there is seen.
#[test]
fn the_firmwares_pages_are_what_is_shown() {
    let pc = Pc::new();
    let (p, _table) = pc.planes();
    let (_, stride) = p.firmware();
    let pages = p.firmware_pages();
    assert_eq!(pages.len() as u64, (u64::from(stride) * u64::from(HEIGHT)).div_ceil(PAGE));
    let (x, y) = (100, 333);
    let at = u64::from(y * stride + x * 4);
    pc.memory.write(pages[(at / PAGE) as usize] + at % PAGE, 0x0000_FF00_00FF_0000);
    let colours = pc.colours();
    let i = (y * WIDTH + x) as usize;
    assert_eq!(colours[i..i + 2], [0xFF_0000, 0x00_FF00]);
    pc.no_breach();
}

#[test]
fn blanks_make_interrupts() {
    let pc = Pc::new();
    let (p, _table) = pc.planes();
    p.alone();
    let blanks = |ms: u32| {
        let (mut interrupts, mut blanks) = (0, 0);
        for _ in 0..ms * 10 {
            pc.pass(100);
            if pc.model.irq() {
                interrupts += 1;
                blanks += u32::from(p.interrupt());
            }
        }
        assert_eq!(interrupts, blanks, "an interrupt came again");
        blanks
    };
    assert_eq!(blanks(100), 0);
    p.vblank(true);
    let seen = blanks(500);
    assert!((29..=31).contains(&seen), "{seen} blanks in half a second at 60 Hz");
    p.vblank(false);
    assert_eq!(blanks(100), 0);
    pc.no_breach();
}

#[test]
fn the_cursor_is_where_it_should_be() {
    let pc = Pc::new();
    let (p, table) = pc.planes();
    assert!(p.has_cursor());
    let blue = pc.picture(&table, STRIDE, HEIGHT, 0x00_00FF);
    let white = pc.picture(&table, 256, 64, 0xFFFF_FFFF);
    p.flip(blue, STRIDE, 88);
    pc.wait(&p);
    p.cursor(Some(white));
    for (x, y) in [(100, 200), (-20, 30), (300, -60), (WIDTH as i32 - 10, HEIGHT as i32 - 5), (-64, 9999)] {
        p.move_cursor(x, y);
        pc.pass(17_000);
        assert!(p.cursor_changed());
        // (Never wholly outside.)
        let (x, y) = (x.max(-63), y.min(HEIGHT as i32 - 1));
        for (i, colour) in pc.colours().into_iter().enumerate() {
            let (px, py) = (i as i32 % WIDTH as i32, i as i32 / WIDTH as i32);
            let on = (x..x + 64).contains(&px) && (y..y + 64).contains(&py);
            assert_eq!(colour, if on { 0xFF_FFFF } else { 0x00_00FF }, "({px}, {py}) with the cursor at ({x}, {y})");
        }
    }
    p.cursor(None);
    pc.pass(17_000);
    assert!(pc.colours().iter().all(|c| *c == 0x00_00FF));
    pc.no_breach();
}

#[test]
fn the_edid_is_read() {
    let pc = Pc::new();
    let (p, _table) = pc.planes();
    let edid = p.edid(&|| {
        pc.pass(1);
        pc.memory.now()
    });
    let edid = edid.expect("the model's screen has one");
    assert!(edid.len() == 128 || edid.len() == 256);
    assert_eq!(edid[..8], [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
    pc.no_breach();
}

/// Every way out, with everything in use: the screen shows the firmware's
/// picture and nothing else, and the plane's registers are as they were.
#[test]
fn every_way_out_leaves_the_screen_as_the_firmware_did() {
    let ways: [fn(Planes); 2] = [|p| p.restore(), drop];
    for way in ways {
        let pc = Pc::new();
        let before = pc.colours();
        let plane = || (0x7_0180..0x7_01AC).step_by(4).map(|reg| pc.model.read(reg)).collect::<Vec<_>>();
        let was = plane();
        let (p, table) = pc.planes();
        let red = pc.picture(&table, STRIDE, HEIGHT, 0xFF_0000);
        p.alone();
        p.vblank(true);
        p.flip(red, STRIDE, 87);
        p.cursor(Some(red));
        p.move_cursor(50, 50);
        pc.wait(&p);
        way(p);
        pc.pass(17_000);
        assert!(pc.colours() == before);
        assert_eq!(plane(), was);
        assert!(!pc.model.irq());
        pc.no_breach();
    }
}
