//! The planes on recorded registers: what a firmware leaves on a lit
//! screen, and every write noted.

use super::*;
use crate::recorder::Recorder;

const WIDTH: u32 = 2560;
const HEIGHT: u32 = 1440;
/// Where the firmware's picture lies, and one to flip to.
const FIRMWARE: u32 = 0x0004_0000;
const PICTURE: u32 = 0x9000_0000;
const STRIDE: u32 = WIDTH * 4;

/// A screen of 2560x1440 on `pipe`, by DisplayPort at port B.
fn lit(pipe: u32) -> Arc<Recorder> {
    let r = Recorder::new();
    for (reg, value) in [
        (LIT, LIT_BOTH),
        (FEEDS, ON | 2 << 27 | 2 << 24 | 0b11 << 1),
        (PIPE_SIZE, (WIDTH - 1) << 16 | (HEIGHT - 1)),
        (PLANE_CONTROL, ON | FORMAT_8888),
        (PLANE_STRIDE, STRIDE / STRIDE_UNIT),
        (PLANE_SIZE, (HEIGHT - 1) << 16 | (WIDTH - 1)),
        (PLANE_ADDRESS, FIRMWARE),
        (PLANE_LIVE, FIRMWARE),
    ] {
        r.put(reg + pipe, value);
    }
    r
}

fn find(r: &Arc<Recorder>) -> Result<Planes, Error> {
    Planes::find(r.clone(), GlobalTable::over(r.clone()))
}

/// The room for a cursor that few firmwares leave.
fn with_room(pipe: u32) -> Arc<Recorder> {
    let r = lit(pipe);
    r.put(PLANE_BUFFER + pipe, 0x1FF << 16);
    r.put(CURSOR_BUFFER + pipe, 0x21F << 16 | 0x200);
    r.put(PLANE_MARK + pipe, ON | 0x20);
    r.put(CURSOR_MARKS[0] + pipe, ON | 7);
    r.put(CURSOR_MARKS[1] + pipe, 7);
    r
}

/// The vertical blank: what was armed is shown.
fn blank(r: &Recorder, pipe: u32) {
    r.put(PLANE_LIVE + pipe, r.written(PLANE_ADDRESS + pipe));
}

#[test]
fn finding_only_reads() {
    for pipe in [0, PIPE, 2 * PIPE] {
        let r = lit(pipe);
        let p = find(&r).unwrap();
        assert_eq!(p.mode(), (WIDTH, HEIGHT, USUAL_REFRESH));
        assert_eq!(p.firmware(), (FIRMWARE, STRIDE));
        assert!(p.flipped());
        assert_eq!(r.writes(), []);
    }
}

#[test]
fn a_flip_writes_three_registers_and_the_address_last() {
    let r = lit(PIPE);
    // Red lowest: a picture has blue there.
    r.put(PLANE_CONTROL + PIPE, ON | FORMAT_8888 | RED_LOWEST | 1 << 3);
    let p = find(&r).unwrap();
    p.flip(PICTURE, STRIDE + 64, 87);
    let flip = [(PLANE_CONTROL + PIPE, ON | FORMAT_8888 | 1 << 3), (PLANE_STRIDE + PIPE, STRIDE / 64 + 1), (PLANE_ADDRESS + PIPE, PICTURE)];
    assert_eq!(r.writes(), flip);
    assert!(!p.flipped());
    blank(&r, PIPE);
    assert!(p.flipped());
    let back = [(PLANE_CONTROL + PIPE, ON | FORMAT_8888 | RED_LOWEST | 1 << 3), (PLANE_STRIDE + PIPE, STRIDE / 64), (PLANE_ADDRESS + PIPE, FIRMWARE)];
    p.unflip();
    assert_eq!(r.writes(), back);
    // The picture is still read until the blank.
    assert!(!p.flipped());
    blank(&r, PIPE);
    assert!(p.flipped());
}

#[test]
fn what_cannot_be_shown_is_no_flip() {
    let r = lit(0);
    let p = find(&r).unwrap();
    let wrong = [
        (PICTURE + 64, STRIDE, 87),
        (PICTURE, STRIDE + 4, 87),
        (PICTURE, STRIDE - 64, 87),
        (PICTURE, (STRIDE_MOST + 1) * STRIDE_UNIT, 87),
        (PICTURE, STRIDE, 28),
    ];
    for (address, stride, format) in wrong {
        assert!(!p.takes(address, stride, format));
        p.flip(address, stride, format);
    }
    assert_eq!(r.writes(), []);
    assert!(p.flipped());
}

/// Whatever is different from what this file knows: hands off.
#[test]
fn a_screen_it_does_not_know_is_left_alone() {
    let other = |reg: u32, value: u32| {
        let r = lit(0);
        r.put(reg, value);
        assert!(find(&r).is_err(), "{reg:#x} = {value:#x}");
        assert_eq!(r.writes(), []);
    };
    let control = ON | FORMAT_8888;
    for bits in [1 << 21, 1 << 22, 1 << 15, 1 << 4, 1 << 10, 4 << 10, 1 << 9, 1 << 8, 1 << 6, 1, 2] {
        other(PLANE_CONTROL, control | bits);
    }
    other(PLANE_CONTROL, FORMAT_8888);
    other(PLANE_CONTROL, ON | 0b0_0100 << 23);
    // Another pipe, or another plane, is lit too.
    other(LIT + PIPE, LIT_BOTH);
    for n in 1..PLANES {
        other(PLANE_CONTROL + n * PLANE, control);
    }
    // On its way on or off, interlaced, or dark.
    for lit in [ON, 1 << 30, LIT_BOTH | 1 << 21, LIT_BOTH | 1 << 22, 0] {
        other(LIT, lit);
    }
    other(PLANE_PLACE, 8 << 16);
    other(PLANE_START, 1);
    other(PLANE_COLOURS, 0b10 << 4);
    other(PLANE_SIZE, (HEIGHT - 1) << 16 | (WIDTH - 2));
    other(PLANE_STRIDE, STRIDE / STRIDE_UNIT - 1);
    other(PIPE_SIZE, 0);
    for reg in SELF_REFRESH.into_iter().chain([COMPRESSION]) {
        other(reg, ON);
    }
    other(HELD_BACK, 1);
}

/// A chip that has gone reads as ones.
#[test]
fn no_chip() {
    struct Gone;
    impl Mmio for Gone {
        fn read(&self, _: u32) -> u32 {
            !0
        }
        fn write(&self, reg: u32, _: u32) {
            panic!("{reg:#x} written");
        }
    }
    let mmio = Arc::new(Gone);
    assert!(Planes::find(mmio.clone(), GlobalTable::over(mmio)).is_err());
}

/// Registers whose clock goes on by 10 microseconds with every read, and
/// whose frames follow it.
struct Running {
    of: Arc<Recorder>,
    time: AtomicU32,
    frame_ns: u64,
}

impl Mmio for Running {
    fn read(&self, reg: u32) -> u32 {
        // (Close to where it starts again from 0.)
        let time = 0xFFFF_0000u32.wrapping_add(self.time.fetch_add(10, Ordering::Relaxed));
        let frames = u64::from(time.wrapping_sub(0xFFFF_0000)) * 1000 / self.frame_ns;
        match reg {
            CLOCK => time,
            FRAMES => frames as u32,
            FRAME_TIME => 0xFFFF_0000u32.wrapping_add((frames * self.frame_ns / 1000) as u32),
            _ => self.of.read(reg),
        }
    }
    fn write(&self, reg: u32, value: u32) {
        self.of.write(reg, value);
    }
}

#[test]
fn the_refresh_is_measured() {
    // 59.951, 143.856 and 23.976 Hz; one frame a second is no refresh.
    for (frame_ns, expected) in [(16_680_289, 59_951), (6_951_395, 143_856), (41_708_375, 23_976), (1_000_000_000, USUAL_REFRESH)] {
        let mmio = Arc::new(Running { of: lit(0), time: AtomicU32::new(0), frame_ns });
        let refresh = Planes::find(mmio.clone(), GlobalTable::over(mmio)).unwrap().mode().2;
        assert!(refresh.abs_diff(expected) <= expected / 10_000, "{refresh} for {expected}");
    }
}

/// The registers of pipe A and port A that may ever be written, by number;
/// typed here once more, so that no slip above goes unnoticed.
const NAMED: [u32; 18] = [
    0x7_0180, 0x7_0188, 0x7_019C, // the plane's control, stride and address
    0x7_0080, 0x7_0084, 0x7_0088, // the cursor's control, address and place
    0x4_4404, 0x4_4408, 0x4_440C, // the pipe's events: held, seen, through
    0x4_4200, 0x19_0010, // the display's events, the chip's
    0x6_4010, 0x6_4014, 0x6_4018, 0x6_401C, 0x6_4020, 0x6_4024, // the port's channel
    0x4_5444, // its power
];

/// `NAMED` for a pipe and a port.
fn named(pipe: u32, port: u32) -> Vec<u32> {
    let mut all = Vec::from(NAMED.map(|reg| match reg {
        0x7_0000..=0x7_0FFF => reg + pipe * 0x1000,
        0x4_4400..=0x4_440F => reg + pipe * 0x10,
        0x6_4000..=0x6_40FF => reg + port * 0x100,
        _ => reg,
    }));
    all.sort_unstable();
    all
}

/// Every register there is, asked for: only the named ones are taken.
#[test]
fn only_named_registers_can_be_written() {
    for pipe in 0..3 {
        let p = find(&with_room(pipe * PIPE)).unwrap();
        let ours: Vec<u32> = (0..0x100_0000).filter(|reg| p.chip.is_ours(*reg)).collect();
        assert_eq!(ours, named(pipe, 1));
    }
    // Without a cursor and without DisplayPort there are fewer.
    let r = lit(0);
    r.put(FEEDS, ON | 2 << 27);
    let p = find(&r).unwrap();
    let ours: Vec<u32> = (0..0x100_0000).filter(|reg| p.chip.is_ours(*reg)).collect();
    let fewer: Vec<u32> = named(0, 0).into_iter().filter(|reg| !matches!(reg, 0x7_0080..=0x7_0088 | 0x6_4000..=0x6_40FF | 0x4_5444)).collect();
    assert_eq!(ours, fewer);
}

#[test]
fn the_blank_is_told_while_asked_for() {
    let r = lit(PIPE);
    let events = EVENTS;
    let p = find(&r).unwrap();
    // Off: nothing of the display's is this driver's.
    assert!(!p.interrupt());
    assert_eq!(r.writes(), []);
    p.vblank(true);
    let on = [(EVENTS_THROUGH + events, 0), (EVENTS_HELD + events, !BLANK), (EVENTS_THROUGH + events, BLANK), (DISPLAY, ON)];
    assert_eq!(r.writes(), on);

    // A blank of pipe B, and an underrun that nobody asked about.
    let seen = BLANK | 1 << 31;
    r.put(EVENTS_SEEN + events, seen);
    r.answer(DISPLAY, ON | 1 << 17);
    assert!(p.interrupt());
    // (The recorder clears nothing: the event stands twice.)
    assert_eq!(r.writes(), [(MASTER, MASTER_DISPLAY), (DISPLAY, 0), (EVENTS_SEEN + events, seen), (EVENTS_SEEN + events, seen), (DISPLAY, ON)]);
    // One without a blank.
    r.put(EVENTS_SEEN + events, 0);
    assert!(!p.interrupt());
    assert_eq!(r.writes(), [(MASTER, MASTER_DISPLAY), (DISPLAY, 0), (DISPLAY, ON)]);

    // An event that this driver cannot clear: the display's stay off.
    r.answer(DISPLAY, ON | 1 << 17 | 1 << 21);
    r.put(EVENTS_SEEN + events, BLANK);
    assert!(p.interrupt());
    assert_eq!(r.writes().last(), Some(&(EVENTS_SEEN + events, BLANK)));

    p.vblank(false);
    assert_eq!(r.writes().last(), Some(&(DISPLAY, 0)));
    // One that was under way is no blank any more, and turns nothing on.
    assert!(!p.interrupt());
    assert!(!r.writes().contains(&(DISPLAY, ON)));
    r.answer(DISPLAY, !0);
    assert!(!p.interrupt());
    assert_eq!(r.writes(), []);
}

/// The chip's own interrupt is the engine's to turn on, if there is one.
#[test]
fn the_master_is_turned_on_only_without_an_engine() {
    for alone in [false, true] {
        let r = lit(0);
        r.put(MASTER, MASTER_ON | 1);
        let p = find(&r).unwrap();
        if alone {
            p.alone();
        }
        let masters = || r.writes().into_iter().filter(|w| w.0 == MASTER).map(|w| w.1).collect::<Vec<_>>();
        p.vblank(true);
        assert_eq!(masters(), if alone { vec![MASTER_ON] } else { vec![] });
        p.interrupt();
        assert_eq!(masters(), if alone { vec![MASTER_DISPLAY, MASTER_ON] } else { vec![MASTER_DISPLAY] });
        p.vblank(false);
        assert_eq!(masters(), if alone { vec![0] } else { vec![] });
        p.restore();
        assert_eq!(masters(), if alone { vec![MASTER_ON] } else { vec![] });
    }
}

#[test]
fn a_cursor_only_where_there_is_room() {
    assert!(find(&with_room(PIPE)).unwrap().has_cursor());
    let r = lit(0);
    let p = find(&r).unwrap();
    assert!(!p.has_cursor());
    p.cursor(Some(PICTURE));
    p.move_cursor(3, 4);
    p.restore();
    let cursors = [CURSOR_CONTROL, CURSOR_ADDRESS, CURSOR_PLACE];
    assert!(!r.writes().iter().any(|w| cursors.contains(&w.0)));
    for (reg, value) in [
        (CURSOR_BUFFER, 0),
        // Too small, or partly the plane's.
        (CURSOR_BUFFER, 0x206 << 16 | 0x200),
        (CURSOR_BUFFER, 0x21F << 16 | 0x1FF),
        (PLANE_BUFFER, 0),
        // No watermark, one beyond the part, and a second unlike the first.
        (CURSOR_MARKS[0], 7),
        (CURSOR_MARKS[0], ON | 0x21),
        (CURSOR_MARKS[1], 0),
        (CURSOR_ROWS, ON | 7),
    ] {
        let r = with_room(0);
        r.put(reg, value);
        assert!(!find(&r).unwrap().has_cursor(), "{reg:#x} = {value:#x}");
    }
}

#[test]
fn a_cursor_is_shown_moved_and_hidden() {
    let r = with_room(PIPE);
    // Two turns at the memory, and gamma from who knows where.
    r.put(CURSOR_CONTROL + PIPE, 2 << 28 | 1 << 26);
    let p = find(&r).unwrap();
    let (control, address, place) = (CURSOR_CONTROL + PIPE, CURSOR_ADDRESS + PIPE, CURSOR_PLACE + PIPE);
    p.cursor(Some(PICTURE));
    assert_eq!(r.writes(), [(control, 2 << 28 | 0x27), (address, PICTURE)]);
    assert!(!p.cursor_changed());
    r.put(CURSOR_LIVE + PIPE, PICTURE);
    assert!(p.cursor_changed());
    let minus = 1 << 15;
    for ((x, y), value) in [
        ((5, 9), 9 << 16 | 5),
        ((-5, 9), 9 << 16 | minus | 5),
        ((0, -9), (minus | 9) << 16),
        // Far outside: one pixel stays.
        ((-1000, i32::MIN), (minus | 63) << 16 | minus | 63),
        ((i32::MAX, 5000), (HEIGHT - 1) << 16 | (WIDTH - 1)),
    ] {
        p.move_cursor(x, y);
        assert_eq!(r.writes(), [(place, value), (address, PICTURE)]);
    }
    p.cursor(None);
    assert_eq!(r.writes(), [(control, 2 << 28), (address, PICTURE)]);
}

/// Whatever was shown last: every way out leaves the plane as it was.
#[test]
fn every_way_out_leaves_the_plane_as_the_firmware_did() {
    let ways: [(&str, fn(Planes)); 3] = [("unflip", |p| p.unflip()), ("restore", |p| p.restore()), ("drop", drop)];
    for (name, way) in ways {
        for flips in 0..3 {
            let r = lit(PIPE);
            let regs = [PLANE_CONTROL, PLANE_STRIDE, PLANE_ADDRESS].map(|reg| reg + PIPE);
            let before = regs.map(|reg| r.written(reg));
            let p = find(&r).unwrap();
            for n in 0..flips {
                p.flip(PICTURE + n * 0x100_0000, STRIDE + 256, 88);
            }
            way(p);
            assert_eq!(regs.map(|reg| r.written(reg)), before, "{name} after {flips} flips");
        }
    }
}

/// With all of it used, `restore` puts every register back but those that
/// only tell or clear.
#[test]
fn restoring_puts_everything_back() {
    let r = with_room(PIPE);
    let events = EVENTS;
    for (reg, value) in [
        (CURSOR_CONTROL + PIPE, 1 << 28),
        (CURSOR_ADDRESS + PIPE, 0x7000),
        (CURSOR_PLACE + PIPE, 0x10_0010),
        (EVENTS_HELD + events, !(1 << 31)),
        (EVENTS_THROUGH + events, 1 << 31),
        (DISPLAY, ON),
        (MASTER, MASTER_ON),
        (0x4_5444, 0b1100),
        (0x6_4110, 0x0003_01FF),
    ] {
        r.put(reg, value);
    }
    let kept: Vec<u32> = named(1, 1).into_iter().filter(|reg| !matches!(reg, 0x4_4418 | 0x6_4114..=0x6_4124)).collect();
    let before: Vec<u32> = kept.iter().map(|reg| r.written(*reg)).collect();
    let p = find(&r).unwrap();
    p.alone();
    p.vblank(true);
    p.interrupt();
    p.cursor(Some(PICTURE));
    p.move_cursor(-3, 700);
    p.flip(PICTURE, STRIDE, 87);
    let clock = AtomicU32::new(0);
    // (Nobody answers.)
    assert_eq!(p.edid(&|| clock.fetch_add(10, Ordering::Relaxed).into()), None);
    p.restore();
    assert_eq!(kept.iter().map(|reg| r.written(*reg)).collect::<Vec<_>>(), before);
}

// ------------------------------------------------------------------ EDID --

/// What a screen's I2C chip does besides answering.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mood {
    Good,
    /// Asks to come back later, every other time in the channel's word and in
    /// I2C's.
    Later,
    /// Gives five bytes at most.
    Short,
    /// Every third message goes wrong.
    Noise,
    /// Not there, or it refuses.
    Silent,
    Refuses,
    /// Never over.
    Stuck,
    /// The second block does not come.
    HalfGone,
}

/// Port B's channel with an EDID behind it, over recorded registers.
struct Sink {
    of: Arc<Recorder>,
    edid: Vec<u8>,
    mood: Mood,
    at: AtomicU32,
    messages: AtomicU32,
    clock: AtomicU32,
}

const CHANNEL: u32 = 0x6_4110;

impl Sink {
    fn new(blocks: usize, mood: Mood) -> Arc<Sink> {
        let mut edid = vec![0; 128 * blocks];
        for (i, b) in edid.iter_mut().enumerate() {
            *b = (i * 7) as u8;
        }
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        edid[126] = blocks as u8 - 1;
        for block in edid.chunks_mut(128) {
            block[127] = 0;
            block[127] = block.iter().fold(0u8, |a, b| a.wrapping_sub(*b));
        }
        let of = lit(0);
        of.put(CHANNEL, 0x0003_01FF);
        Arc::new(Sink { of, edid, mood, at: AtomicU32::new(0), messages: AtomicU32::new(0), clock: AtomicU32::new(0) })
    }

    fn planes(self: &Arc<Sink>) -> Planes {
        Planes::find(self.clone(), GlobalTable::over(self.clone())).unwrap()
    }

    fn read_edid(&self, p: &Planes) -> Option<Vec<u8>> {
        p.edid(&|| self.clock.fetch_add(5, Ordering::Relaxed).into())
    }

    /// The answer to a message; None: none came.
    fn answer(&self, message: &[u8]) -> Option<Vec<u8>> {
        let n = self.messages.fetch_add(1, Ordering::Relaxed);
        assert_eq!((message[1], message[2]), (0, 0x50), "to the EDID's chip");
        let length = usize::from(message[3]) + 1;
        let at = self.at.load(Ordering::Relaxed) as usize;
        match self.mood {
            Mood::Silent => return None,
            Mood::Refuses => return Some(vec![0x40]),
            Mood::Later if n % 4 == 0 => return Some(vec![0x20]),
            Mood::Later if n % 4 == 2 => return Some(vec![0x80]),
            Mood::Noise if n % 3 == 0 => return None,
            Mood::HalfGone if at >= 128 => return Some(vec![0x10]),
            _ => {}
        }
        // Read or write, with more to come but for the block's last.
        if message[0] == 0x40 {
            assert_eq!((length, message.len()), (1, 5));
            self.at.store(message[4].into(), Ordering::Relaxed);
            return Some(vec![0]);
        }
        assert_eq!((message.len(), length <= 16), (4, true));
        let given = if self.mood == Mood::Short { length.min(5) } else { length };
        let last = (at + length).is_multiple_of(128);
        assert_eq!(message[0], if last { 0x10 } else { 0x50 });
        self.at.store((at + given) as u32, Ordering::Relaxed);
        Some([&[0], &self.edid[at..at + given]].concat())
    }
}

impl Mmio for Sink {
    fn read(&self, reg: u32) -> u32 {
        self.of.read(reg)
    }

    fn write(&self, reg: u32, value: u32) {
        self.of.write(reg, value);
        if reg == 0x4_5444 {
            // The power follows at once; the register before asks for none.
            self.of.put(reg, value & 0b10_1010 | (value & 0b10_1010) >> 1);
        }
        if reg != CHANNEL || value & 1 << 31 == 0 {
            return;
        }
        assert_ne!(self.of.written(0x4_5444) & 0b0100, 0, "a message without power");
        assert_eq!(value & !(0x1F << 20), 0b1101_1110 << 24 | 7 << 5 | 31, "all told is cleared, the longest wait, the usual pulses");
        if self.mood == Mood::Stuck {
            return;
        }
        let word = |i: u32| self.of.written(CHANNEL + 4 + i / 4 * 4) >> (24 - 8 * (i % 4));
        let message: Vec<u8> = (0..value >> 20 & 0x1F).map(|i| word(i) as u8).collect();
        let Some(answer) = self.answer(&message) else {
            let how = if self.messages.load(Ordering::Relaxed) % 2 == 0 { 1 << 28 } else { 1 << 25 | 1 << 30 };
            return self.of.put(CHANNEL, how);
        };
        for (i, bytes) in answer.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..bytes.len()].copy_from_slice(bytes);
            self.of.put(CHANNEL + 4 + 4 * i as u32, u32::from_be_bytes(word));
        }
        self.of.put(CHANNEL, 1 << 30 | (answer.len() as u32) << 20);
    }
}

#[test]
fn an_edid_is_read_whatever_the_screen_is_like() {
    use Mood::*;
    for (blocks, mood, gives) in [(1, Good, 1), (2, Good, 2), (2, Later, 2), (2, Short, 2), (2, Noise, 2), (2, HalfGone, 1), (1, Silent, 0), (1, Refuses, 0), (1, Stuck, 0)] {
        let s = Sink::new(blocks, mood);
        let p = s.planes();
        assert_eq!(s.of.writes(), []);
        let edid = s.read_edid(&p);
        assert_eq!(edid.as_deref(), (gives != 0).then(|| &s.edid[..128 * gives]), "{blocks} blocks, {mood:?}");
        // Channel and power are as before, and nothing else was written.
        assert_eq!((s.of.written(CHANNEL), s.of.written(0x4_5444)), (0x0003_01FF, 0), "{mood:?}");
        assert!(s.of.writes().iter().all(|w| w.0 == 0x4_5444 || (CHANNEL..=CHANNEL + 20).contains(&w.0)));
    }
}

#[test]
fn a_wrong_edid_is_none() {
    // A wrong sum; not an EDID though the sum is right.
    for change in [|e: &mut Vec<u8>| e[60] ^= 1, |e: &mut Vec<u8>| e.swap(0, 1)] {
        let mut s = Sink::new(1, Mood::Good);
        change(&mut Arc::get_mut(&mut s).unwrap().edid);
        assert_eq!(s.read_edid(&s.planes()), None);
    }
}

#[test]
fn power_is_asked_for_only_where_that_is_enough() {
    // The firmware's request keeps it on: not ours to touch.
    let s = Sink::new(1, Mood::Good);
    s.of.put(0x4_5444, 0b0100);
    assert!(s.read_edid(&s.planes()).is_some());
    assert!(!s.of.writes().iter().any(|w| w.0 == 0x4_5444));
    // A type C port without power, HDMI, and a display about to sleep.
    let refused = |reg: u32, value: u32| {
        let s = Sink::new(1, Mood::Good);
        s.of.put(reg, value);
        let p = s.planes();
        assert_eq!(s.read_edid(&p), None);
        assert_eq!(s.of.writes(), []);
    };
    refused(FEEDS, ON | 4 << 27 | 2 << 24);
    refused(FEEDS, ON | 2 << 27);
    refused(0x4_5504, 1);
}
