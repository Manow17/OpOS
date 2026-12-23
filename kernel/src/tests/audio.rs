//! Self-tests of the audio devices (Phase 7, piece 5), on the null card so
//! that they need no sound card; `audio_on_the_hda_card` runs the main ones
//! again on one.
//!
//! w32audio.exe (win/samples) is both sides of the interface: the mixer
//! (started by the kernel in audiodg.exe's place) and the programs that
//! play. Its players number their frames and its mixer checks every frame
//! it takes, so a frame lost, repeated or read from a ring that was given
//! back fails a run. Where a test needs a program that is caught between
//! two calls, a process that never runs lends its handle table and the
//! test makes the calls.

use super::{TestResult, Tests};
use crate::audio::{self, Handle, Program, abi};
use crate::arch::cpu;
use crate::fwcfg;
use crate::mm::pmm;
use crate::ntstatus as nt;
use crate::percpu;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process, names};
use crate::registry::{self, KeyObject, Pick};
use crate::sched::{self, Thread};
use crate::sync::SpinLock;
use crate::time;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_winabi::plain::Plain;

pub const TESTS: Tests = &[
    ("audio_null_card_keeps_time", audio_null_card_keeps_time),
    ("audio_null_card_behind_a_real_one", audio_null_card_behind_a_real_one),
    ("audio_render_device", audio_render_device),
    ("audio_late_periods", audio_late_periods),
    ("audio_levels_and_sessions", audio_levels_and_sessions),
    ("audio_volumes_kept", audio_volumes_kept),
    ("audio_codes_from_user_mode", audio_codes_from_user_mode),
    ("audio_program_and_mixer", audio_program_and_mixer),
    ("audio_mixer_keeps_its_priority", audio_mixer_keeps_its_priority),
    ("audio_players_killed", audio_players_killed),
    ("audio_mixer_killed_and_replaced", audio_mixer_killed_and_replaced),
    ("audio_mixer_that_never_comes", audio_mixer_that_never_comes),
    ("audio_mixer_starts_under_load", audio_mixer_starts_under_load),
    ("audio_stream_limit", audio_stream_limit),
    ("audio_handles_in_every_order", audio_handles_in_every_order),
    ("audio_on_the_hda_card", audio_on_the_hda_card),
];

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

const PROGRAM: &str = "w32audio.exe";
/// Longest any of its runs may take on a busy host.
const LIMIT_MS: u64 = 120_000;
const KILLED: nt::NtStatus = 0xDEAD;

/// Waits (10 s at most) until `done`.
fn soon(what: &str, mut done: impl FnMut() -> bool) -> TestResult {
    let deadline = cpu::rdtsc() + time::us_to_ticks(10_000_000);
    while !done() {
        check!(cpu::rdtsc() < deadline, "not within 10 s: {what}");
        sched::sleep_ms(5);
    }
    Ok(())
}

/// What a call takes or gives when that is nothing.
#[derive(Clone, Copy)]
struct Nothing;

// SAFETY: it has no bytes.
unsafe impl Plain for Nothing {}

// ----------------------------------------------- a process that only lends

/// A process whose thread never runs: the test makes its calls.
struct Lent {
    process: Arc<Process>,
    _thread: Arc<Thread>,
}

impl Lent {
    fn new() -> Result<Lent, String> {
        let (process, thread) = proc::spawn_suspended("spin.exe", 0).map_err(|e| format!("spin.exe: {}", nt::name(e)))?;
        Ok(Lent { process, _thread: thread })
    }

    fn open(&self, device: &str) -> Result<Arc<Handle>, nt::NtStatus> {
        audio::open(&self.process, device).unwrap_or(Err(nt::OBJECT_NAME_NOT_FOUND))
    }

    /// One control call: a structure in, a structure out.
    fn call<I: Plain, O: Plain>(&self, h: &Handle, code: u32, input: &I) -> Result<O, nt::NtStatus> {
        let mut reply = vec![0u8; size_of::<O>()];
        let n = audio::ioctl(h, &self.process, code, input.as_bytes(), &mut reply)?;
        assert!(n == size_of::<O>(), "{n} bytes of reply to code {code:#x}");
        Ok(O::from_bytes(&reply).expect("as long as it is"))
    }

    /// A stream that has a format and an event.
    fn stream(&self) -> Result<(Arc<Handle>, abi::StreamOpened, Arc<Event>), nt::NtStatus> {
        let s = self.open(abi::STREAM)?;
        let opened = self.call(&s, abi::FORMAT, &format([0; 16]))?;
        let event = Arc::new(Event::new(true, false));
        let h = self.process.handles.lock().insert(Object::Event(event.clone())).map_err(|(e, _)| e)?;
        self.call::<u64, Nothing>(&s, abi::EVENT, &h)?;
        Ok((s, opened, event))
    }

    fn state(&self, stream: &Handle) -> Result<u32, String> {
        self.call::<Nothing, abi::StreamInfo>(stream, abi::INFO, &Nothing).map(|i| i.state).map_err(|e| format!("INFO: {}", nt::name(e)))
    }

    fn end(&self) -> TestResult {
        proc::terminate(&self.process, KILLED);
        proc::wait_exit(&self.process, 10_000).map(|_| ()).ok_or_else(|| String::from("a process that never ran did not end"))
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

fn format(session: [u8; 16]) -> abi::StreamFormat {
    abi::StreamFormat { rate: 48_000, channels: 2, mask: 0, sample: abi::SAMPLE_I16, ring: 4_800, flags: 0, session }
}

// ------------------------------------------------------- w32audio's runs --

/// The test's surroundings: which mixer is started, on which output, and
/// the events the program looks for. Put back when dropped.
struct Stage {
    before: Program,
    quit: Arc<Event>,
    step: Arc<Event>,
    _names: [Object; 2],
}

impl Stage {
    fn new(args: &'static str, limit_ms: u32, output: u32) -> Result<Stage, String> {
        end_mixer()?;
        audio::set_output(output).map_err(|e| format!("SET_OUTPUT {output:#x}: {}", nt::name(e)))?;
        let named = |name: &str, manual: bool| {
            let event = Arc::new(Event::new(manual, false));
            let (o, _) = names::create(name, false, false, names::Kind::Event, || Object::Event(event.clone())).map_err(|e| format!("event {name}: {}", nt::name(e)))?;
            Ok::<_, String>((event, o))
        };
        let (quit, a) = named("OpOS-AudioQuit", true)?;
        let (step, b) = named("OpOS-AudioStep", false)?;
        Ok(Stage { before: audio::set_program(Program { name: PROGRAM, args, limit_ms }), quit, step, _names: [a, b] })
    }

    /// Has the mixer end by itself, and looks at what it found.
    fn quit(&self) -> TestResult {
        let mixer = audio::started().ok_or("no mixer runs")?;
        self.quit.set();
        let status = proc::wait_exit(&mixer, LIMIT_MS).ok_or("the mixer did not end")?;
        check!(status == 0, "the mixer: {status} check(s) failed ({:#x})", status as u32);
        soon("the mixer's end seen", || audio::started().is_none())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.quit.set();
        audio::set_program(self.before);
        if let Some(p) = audio::started() {
            let _ = proc::wait_exit(&p, 5_000);
        }
        let _ = end_mixer();
        let _ = audio::set_output(abi::DEFAULT);
    }
}

fn end_mixer() -> TestResult {
    if let Some(p) = audio::started() {
        proc::terminate(&p, KILLED);
    }
    soon("the mixer's end", || audio::started().is_none())
}

fn start(args: &str) -> Result<Arc<Process>, String> {
    proc::spawn_args(PROGRAM, args).map_err(|e| format!("{PROGRAM} {args}: {}", nt::name(e)))
}

/// Waits for a run to end without a failed check.
fn passed(p: &Arc<Process>, args: &str) -> TestResult {
    let Some(status) = proc::wait_exit(p, LIMIT_MS) else {
        proc::terminate(p, KILLED);
        return Err(format!("{PROGRAM} {args} did not end within {LIMIT_MS} ms"));
    };
    check!(status == 0, "{PROGRAM} {args}: {status} check(s) failed ({:#x})", status as u32);
    Ok(())
}

fn run(args: &str) -> TestResult {
    passed(&start(args)?, args)
}

/// Runs `f` twice; the second time must leave no stream, session or page.
/// (The first loads what stays: the programs' images.)
fn leaves_nothing(mut f: impl FnMut() -> TestResult) -> TestResult {
    f()?;
    soon("no stream left", || audio::counts() == (0, 0))?;
    sched::sleep_ms(50);
    let frames = pmm::user_frames();
    f()?;
    soon("no stream left", || audio::counts() == (0, 0))?;
    let same = soon("the pages back", || pmm::user_frames() <= frames);
    same.map_err(|_| format!("user pages {frames} -> {}", pmm::user_frames()))
}

/// The null card's output (always there while the self-tests run).
fn null_output() -> Result<u32, String> {
    audio::outputs().iter().find(|o| o.kind == abi::KIND_NULL).map(|o| o.id).ok_or_else(|| String::from("no null card"))
}

// ---------------------------------------------------------------- tests --

fn audio_null_card_keeps_time() -> TestResult {
    let bad = |e| format!("{}", nt::name(e));
    let output = null_output()?;
    let p = Lent::new()?;
    for (rate, period) in [(48_000u32, 480u32), (44_100, 448), (192_000, 1_920)] {
        let card = p.open(abi::RENDER).map_err(bad)?;
        let how = abi::OpenOutput { output, rate, bits: abi::BITS_16, period, periods: 4, reserved: 0 };
        let _: abi::OpenedOutput = p.call(&card, abi::OPEN, &how).map_err(bad)?;
        let now = || p.call::<_, abi::OutputNow>(&card, abi::WAIT, &abi::WaitOutput { periods: 0, serial: 0, timeout: 0 }).map_err(bad);
        let tell = |code| p.call::<Nothing, Nothing>(&card, code, &Nothing).map_err(bad);
        check!(now()?.position == 0, "a card just opened has played");
        let t0 = time::now_100ns();
        tell(abi::START)?;
        let t1 = time::now_100ns();
        let mut last = now()?;
        // The position is the clock's: between what has passed since after
        // and since before the start.
        while last.time < t1 + 3_000_000 {
            let n = now()?;
            check!(n.position >= last.position && n.time >= last.time, "the position went back: {} to {}", last.position, n.position);
            let frames = |since: u64| n.time.saturating_sub(since) * u64::from(rate) / 10_000_000;
            check!(n.position + 1 >= frames(t1) && n.position <= frames(t0) + 1, "{} frames at {rate} Hz, not {} to {}", n.position, frames(t1), frames(t0));
            last = n;
            sched::sleep_ms(3);
        }
        tell(abi::STOP)?;
        let stopped = now()?;
        let whole = stopped.position / u64::from(period);
        check!(stopped.periods <= whole && stopped.periods + 2 >= whole, "{} periods told of, {whole} played at {rate} Hz", stopped.periods);
        sched::sleep_ms(30);
        let later = now()?;
        check!((later.position, later.periods) == (stopped.position, stopped.periods), "a stopped card played on");
        // It goes on from where it stopped.
        tell(abi::START)?;
        soon("the clock to go on", || now().is_ok_and(|n| n.position > stopped.position + u64::from(period) && n.periods > stopped.periods))?;
    }
    Ok(())
}

fn audio_render_device() -> TestResult {
    let id = null_output()?;
    // Its image's pages stay from now on.
    drop(Lent::new()?);
    let frames = pmm::user_frames();
    {
        let (a, b) = (Lent::new()?, Lent::new()?);
        let mine = a.open(abi::RENDER).map_err(|e| format!("RENDER: {}", nt::name(e)))?;
        check!(b.open(abi::RENDER).err() == Some(nt::SHARING_VIOLATION), "two processes have the output");
        let how = abi::OpenOutput { output: id, rate: 48_000, bits: abi::BITS_16, period: 480, periods: 4, reserved: 0 };
        let opened: abi::OpenedOutput = a.call(&mine, abi::OPEN, &how).map_err(|e| format!("OPEN: {}", nt::name(e)))?;
        check!(opened.frame == 4 && opened.bytes == 4 * 480 * 4, "{} bytes of {} a frame", opened.bytes, opened.frame);
        // A program and the card share its pages: all there, and zero.
        let Some(Object::Section(section)) = a.process.handles.lock().get(opened.section) else { return Err(String::from("no section")) };
        let crate::syscall::section::SectionObject::Data(data) = &*section.object else { return Err(String::from("an image")) };
        for i in 0..data.segment.pages() {
            let f = data.segment.frame(i);
            check!(f != 0, "page {i} of the buffer is not there");
            // SAFETY: a frame the section holds, in the direct map.
            let page = unsafe { core::slice::from_raw_parts(crate::mm::phys_to_virt(f) as *const u8, 4096) };
            check!(page.iter().all(|&x| x == 0), "page {i} of the buffer is not zero");
        }
        a.call::<Nothing, Nothing>(&mine, abi::START, &Nothing).map_err(|e| format!("START: {}", nt::name(e)))?;
        let mut now: abi::OutputNow = a.call(&mine, abi::WAIT, &abi::WaitOutput { periods: u64::MAX, serial: 0, timeout: 0 }).map_err(|e| format!("WAIT: {}", nt::name(e)))?;
        for _ in 0..20 {
            let next: abi::OutputNow = a.call(&mine, abi::WAIT, &abi::WaitOutput { periods: now.periods, serial: now.serial, timeout: 5_000 }).map_err(|e| format!("WAIT: {}", nt::name(e)))?;
            check!(next.periods > now.periods && next.position >= now.position && next.time >= next.period_time, "period {} at {}, then {} at {}", now.periods, now.position, next.periods, next.position);
            check!(next.position >= next.periods * 480, "{} periods told of at frame {}", next.periods, next.position);
            now = next;
        }
        // Whoever fills the buffer is stuck: what was played falls silent.
        for i in 0..data.segment.pages() {
            // SAFETY: as above; the card only keeps time.
            unsafe { core::ptr::write_bytes(crate::mm::phys_to_virt(data.segment.frame(i)) as *mut u8, 0x55, 4096) };
        }
        let loud = |i: usize| {
            // SAFETY: as above; the buffer's bytes lie in its first pages.
            unsafe { (crate::mm::phys_to_virt(data.segment.frame(i as u64 / 4096)) as *const u8).add(i % 4096).read_volatile() != 0 }
        };
        soon("silence", || !(0..opened.bytes as usize).any(loud))?;
        check!(loud(opened.bytes as usize), "what lies behind the buffer was cleared");
        // The process ends while the card plays its pages.
        drop(mine);
        a.end()?;
        let again = b.open(abi::RENDER).map_err(|e| format!("RENDER, given back: {}", nt::name(e)))?;
        let _: abi::OpenedOutput = b.call(&again, abi::OPEN, &how).map_err(|e| format!("OPEN, given back: {}", nt::name(e)))?;
    }
    soon("the pages back", || pmm::user_frames() <= frames).map_err(|_| format!("user pages {frames} -> {}", pmm::user_frames()))
}

fn output(id: u32, kind: u32, plugged: u32) -> abi::Output {
    abi::Output { id, kind, plugged, rates: 0, bits: 0, quietest: 0, loudest: 0, reserved: 0, name: [0; 64] }
}

/// Programs are not offered the null card beside a real one, but the mixer
/// always finds it, for a card that fails: also behind more outputs than an
/// answer has room for.
fn audio_null_card_behind_a_real_one() -> TestResult {
    let kinds = |all: &[abi::Output]| (all.len(), all.iter().filter(|o| o.kind == abi::KIND_NULL).count());
    let real = |n: usize| (0..n as u32).map(|i| output(i, abi::KIND_LINE, 1));
    let none = output(0x100, abi::KIND_NULL, 1);
    let both: Vec<_> = real(2).chain([none]).collect();
    check!(kinds(&audio::offered(both.clone(), false)) == (2, 0), "the null card is offered beside a real one");
    check!(kinds(&audio::offered(both, true)) == (3, 1), "no null card on a machine that runs tests");
    check!(kinds(&audio::offered(vec![none], false)) == (1, 1), "no output without a card");
    let many: Vec<_> = real(abi::MAX_OUTPUTS + 3).chain([none]).collect();
    check!(kinds(&audio::shortened(many)) == (abi::MAX_OUTPUTS, 1), "the null card was cut off");
    // The mixer's own list has it whatever programs are offered.
    let p = Lent::new()?;
    let render = p.open(abi::RENDER).map_err(|e| format!("RENDER: {}", nt::name(e)))?;
    let all: abi::Outputs = p.call(&render, abi::OUTPUTS, &Nothing).map_err(|e| format!("OUTPUTS: {}", nt::name(e)))?;
    check!(kinds(&all.outputs[..all.count as usize]).1 == 1, "the mixer sees no null card");
    Ok(())
}

fn audio_levels_and_sessions() -> TestResult {
    // Which output plays.
    let (speaker, phones) = (abi::KIND_SPEAKER, abi::KIND_HEADPHONES);
    let all = [output(0, speaker, 1), output(1, phones, 1), output(2, abi::KIND_LINE, 0)];
    check!(audio::resolve(&all, abi::DEFAULT) == 1, "headphones come first");
    check!(audio::resolve(&all, 0) == 0, "the chosen one plays");
    check!(audio::resolve(&all, 2) == 1, "one that is not plugged in does not");
    check!(audio::resolve(&[output(0, abi::KIND_LINE, 0), output(1, speaker, 1), output(2, phones, 0)], abi::DEFAULT) == 1);
    check!(audio::resolve(&[output(5, speaker, 0)], abi::DEFAULT) == 5, "some output always plays");
    check!(audio::resolve(&[], 7) == 0);
    let none = output(0x100, abi::KIND_NULL, 1);
    check!(audio::resolve(&[output(0, abi::KIND_LINE, 0), none], abi::DEFAULT) == 0, "the null card before a real one");
    check!(audio::resolve(&[output(0, speaker, 1), none], 0x100) == 0x100 && audio::resolve(&[none], abi::DEFAULT) == 0x100);
    // Peaks are compared without floating point.
    check!(audio::louder(0.25, 0.5).to_bits() == 0.5f32.to_bits() && audio::louder(0.5, 0.25).to_bits() == 0.5f32.to_bits());
    check!(audio::louder(f32::NAN, 0.25).to_bits() == 0.25f32.to_bits() && audio::louder(-1.0, -0.0).to_bits() == 0);

    let bad = |e| format!("{}", nt::name(e));
    let (a, b) = (Lent::new()?, Lent::new()?);
    let control = a.open(abi::CONTROL).map_err(bad)?;
    check!(audio::started().is_none(), "volumes need a mixer");
    let levels = || -> Result<(abi::Levels, Vec<abi::Session>), String> {
        let mut reply = vec![0u8; size_of::<abi::Levels>() + abi::MAX_SESSIONS * size_of::<abi::Session>()];
        let n = audio::ioctl(&control, &a.process, abi::LEVELS, &[], &mut reply).map_err(bad)?;
        let (head, records) = reply[..n].split_at(size_of::<abi::Levels>());
        let head = abi::Levels::from_bytes(head).ok_or("no head")?;
        let sessions: Vec<_> = records.chunks(size_of::<abi::Session>()).filter_map(abi::Session::from_bytes).collect();
        check!(sessions.len() == head.count as usize, "{} of {} sessions", sessions.len(), head.count);
        Ok((head, sessions))
    };
    check!(levels()?.0.count == 0, "sessions before any stream");
    // Two streams of one session, one of another, and the same GUID in
    // another process: three sessions.
    let mut streams = Vec::new();
    for (who, id) in [(&a, [0; 16]), (&a, [0; 16]), (&a, [7; 16]), (&b, [7; 16])] {
        let s = who.open(abi::STREAM).map_err(bad)?;
        let _: abi::StreamOpened = who.call(&s, abi::FORMAT, &format(id)).map_err(bad)?;
        streams.push(s);
    }
    let (head, sessions) = levels()?;
    check!(sessions.len() == 3 && sessions.iter().all(|s| s.active == 0 && s.level.muted == 0 && s.level.volume.to_bits() == 1.0f32.to_bits()));
    let program: Vec<u16> = "spin.exe".encode_utf16().collect();
    check!(sessions.iter().all(|s| s.program.starts_with(&program) && s.program[program.len()] == 0), "a session's program is not spin.exe");
    // A level is the session's, whoever sets it, and moves the serial once.
    let quiet = abi::Level { volume: 0.25, muted: 1 };
    let set = abi::SessionLevel { id: [7; 16], process: b.process.pid as u32, reserved: 0, level: quiet };
    for _ in 0..2 {
        a.call::<_, Nothing>(&control, abi::SET_SESSION, &set).map_err(bad)?;
    }
    let (after, sessions) = levels()?;
    check!(after.serial == head.serial.wrapping_add(1), "serial {} -> {} for one change", head.serial, after.serial);
    let muted: Vec<_> = sessions.iter().filter(|s| s.level.muted == 1).collect();
    check!(muted.len() == 1 && muted[0].process == b.process.pid as u32 && muted[0].level.volume.to_bits() == 0.25f32.to_bits());
    // A session outlives its streams, and keeps its level; not its process.
    drop(streams.pop());
    check!(levels()?.1.iter().any(|s| s.level.muted == 1), "a session's level went with its stream");
    let s = b.open(abi::STREAM).map_err(bad)?;
    let _: abi::StreamOpened = b.call(&s, abi::FORMAT, &format([7; 16])).map_err(bad)?;
    check!(levels()?.1.iter().filter(|s| s.level.muted == 1).count() == 1);
    drop(s);
    b.end()?;
    check!(levels()?.0.count == 2, "a session outlived its process");
    drop(streams);
    a.end()?;
    check!(audio::counts() == (0, 0), "{:?} streams and sessions left", audio::counts());
    forget_kept()
}

fn audio_late_periods() -> TestResult {
    // Periods counted, the card's frame at the interrupt; those counted
    // then, and how many of them came late. A period is 480 frames.
    for (count, position, want) in [
        (0, 480, (1, 0)),
        (0, 720, (1, 0)),
        (0, 721, (1, 1)),
        // One for two, and for five of which the last just ended.
        (0, 960, (2, 2)),
        (3, 8 * 480, (8, 5)),
        // A card whose position is a little behind its interrupt.
        (3, 4 * 480 - 240, (4, 0)),
        // What came with the one before.
        (3, 3 * 480 + 100, (3, 0)),
        (8, 0, (8, 0)),
    ] {
        let got = audio::reached(count, position, 480);
        check!(got == want, "frame {position} after {count} periods: {got:?}, not {want:?}");
    }
    Ok(())
}

const KEPT: &str = "\\Registry\\Machine\\SOFTWARE\\OpOS\\Audio";
const KEPT_PROGRAM: &str = "\\Registry\\User\\.DEFAULT\\Software\\OpOS\\Audio\\Programs\\spin.exe";
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn key(path: &str) -> Option<KeyObject> {
    registry::open(None, &wide(path), None, registry::KEY_ALL_ACCESS).ok().map(|k| k.0)
}

fn kept(path: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    registry::with_value(&key(path)?, Pick::Name(&wide(name)), |v| (v.kind, v.data.clone())).ok()
}

fn keeps_level(path: &str, l: abi::Level) -> bool {
    let is = |name, v: u32| kept(path, name) == Some((REG_DWORD, v.to_le_bytes().to_vec()));
    is("Volume", l.volume.to_bits()) && is("Muted", l.muted)
}

/// Lets the last changes be written, and removes them.
fn forget_kept() -> TestResult {
    sched::sleep_ms(1_500);
    for path in [KEPT, KEPT_PROGRAM] {
        if let Some(k) = key(path) {
            registry::delete(&k).map_err(|e| format!("{path}: {}", nt::name(e)))?;
        }
    }
    Ok(())
}

fn audio_volumes_kept() -> TestResult {
    let bad = |e| format!("{}", nt::name(e));
    let null = null_output()?;
    forget_kept()?;
    let full = abi::Level { volume: 1.0, muted: 0 };
    let (a, b) = (Lent::new()?, Lent::new()?);
    let control = a.open(abi::CONTROL).map_err(bad)?;
    let levels = |id: u8| -> Result<(abi::Levels, Option<abi::Level>), String> {
        let mut reply = vec![0u8; size_of::<abi::Levels>() + abi::MAX_SESSIONS * size_of::<abi::Session>()];
        let n = audio::ioctl(&control, &a.process, abi::LEVELS, &[], &mut reply).map_err(bad)?;
        let (head, records) = reply[..n].split_at(size_of::<abi::Levels>());
        let session = records.chunks(size_of::<abi::Session>()).filter_map(abi::Session::from_bytes).find(|s| s.id == [id; 16]);
        Ok((abi::Levels::from_bytes(head).ok_or("no head")?, session.map(|s| s.level)))
    };
    let same = |a: abi::Level, b: abi::Level| (a.volume.to_bits(), a.muted) == (b.volume.to_bits(), b.muted);
    let (master, own) = (abi::Level { volume: 0.5, muted: 1 }, abi::Level { volume: 0.25, muted: 0 });
    let t0 = time::now_100ns();
    a.call::<_, Nothing>(&control, abi::SET_OUTPUT, &null).map_err(bad)?;
    a.call::<_, Nothing>(&control, abi::SET_SESSION, &abi::SessionLevel { id: [1; 16], process: a.process.pid as u32, reserved: 0, level: own }).map_err(bad)?;
    a.call::<_, Nothing>(&control, abi::SET_MASTER, &master).map_err(bad)?;
    // Another process of the program has the level before the registry does.
    let named = |id: u8| abi::SessionName { id: [id; 16], name: [0; 64] };
    let others = b.open(abi::CONTROL).map_err(bad)?;
    b.call::<_, Nothing>(&others, abi::NAME_SESSION, &named(2)).map_err(bad)?;
    check!(levels(2)?.1.is_some_and(|l| same(l, own)), "a program's level is not its next process's");
    let early = kept(KEPT, "Volume").is_some() || key(KEPT_PROGRAM).is_some();
    check!(!early || time::now_100ns() > t0 + 9_000_000, "written while it may still change");
    soon("the volumes written", || keeps_level(KEPT, master) && keeps_level(KEPT_PROGRAM, own))?;
    let name: Vec<u8> = "No sound card\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    check!(kept(KEPT, "Output") == Some((REG_SZ, name)), "the output is kept as {:?}", kept(KEPT, "Output"));
    // The sessions gone, the registry has it.
    b.end()?;
    a.call::<_, Nothing>(&control, abi::NAME_SESSION, &named(3)).map_err(bad)?;
    check!(levels(3)?.1.is_some_and(|l| same(l, own)), "a new session's level is not the registry's");

    // As at start-up: what the registry has, if it is right.
    let k = key(KEPT).ok_or("no key")?;
    let set = |name: &str, kind: u32, data: &[u8]| registry::set_value(&k, &wide(name), kind, data).map_err(bad);
    let dword = |name: &str, v: u32| set(name, REG_DWORD, &v.to_le_bytes());
    dword("Volume", 0.75f32.to_bits())?;
    dword("Muted", 0)?;
    audio::read_kept();
    let now = levels(0)?.0;
    check!(same(now.master, abi::Level { volume: 0.75, muted: 0 }) && now.chosen == null, "the kept volumes were not taken");
    for (volume, muted) in [(f32::NAN.to_bits(), 0), (2.0f32.to_bits(), 0), ((-0.5f32).to_bits(), 0), (0, 2)] {
        dword("Volume", volume)?;
        dword("Muted", muted)?;
        set("Output", REG_SZ, &[b'x', 0, 0, 0])?;
        audio::read_kept();
        let now = levels(0)?.0;
        check!(same(now.master, abi::Level { volume: 0.75, muted: 0 }) && now.chosen == null, "volume {volume:#x}, muted {muted} taken from the registry");
    }
    dword("Muted", 0)?;
    set("Volume", REG_SZ, &0.5f32.to_bits().to_le_bytes())?;
    audio::read_kept();
    check!(same(levels(0)?.0.master, abi::Level { volume: 0.75, muted: 0 }), "a string was taken for a volume");

    // The system's end does not wait for a change to rest.
    a.call::<_, Nothing>(&control, abi::SET_MASTER, &master).map_err(bad)?;
    audio::save_kept();
    check!(keeps_level(KEPT, master), "the last change was not saved at once");

    // Back to what a new system has; no output chosen is no value.
    a.call::<_, Nothing>(&control, abi::SET_MASTER, &full).map_err(bad)?;
    a.call::<_, Nothing>(&control, abi::SET_OUTPUT, &abi::DEFAULT).map_err(bad)?;
    a.call::<_, Nothing>(&control, abi::SET_SESSION, &abi::SessionLevel { id: [1; 16], process: a.process.pid as u32, reserved: 0, level: full }).map_err(bad)?;
    soon("the defaults written", || keeps_level(KEPT, full) && keeps_level(KEPT_PROGRAM, full) && kept(KEPT, "Output").is_none())?;
    drop((control, others));
    a.end()?;
    check!(audio::counts() == (0, 0), "{:?} streams and sessions left", audio::counts());
    forget_kept()
}

fn audio_codes_from_user_mode() -> TestResult {
    end_mixer()?;
    leaves_nothing(|| run("mixcodes"))?;
    let stage = Stage::new("mixer", 10_000, null_output()?)?;
    leaves_nothing(|| run("codes"))?;
    stage.quit()
}

/// Programs playing through a mixer that the first one's START starts.
fn play_on(output: u32) -> TestResult {
    for mixer in ["mixer", "mixer slow"] {
        leaves_nothing(|| {
            let stage = Stage::new(mixer, 10_000, output)?;
            check!(audio::started().is_none(), "a mixer runs before anything plays");
            // Alone, then four at once.
            run("play 24000")?;
            let four: Vec<_> = (0..4).map(|_| start("play 48000")).collect::<Result<_, _>>()?;
            four.iter().try_for_each(|p| passed(p, "play 48000"))?;
            stage.quit()
        })?;
    }
    Ok(())
}

fn audio_program_and_mixer() -> TestResult {
    play_on(null_output()?)
}

/// No program puts the mixer's thread back among its own by changing the
/// priority of the mixer's process.
fn audio_mixer_keeps_its_priority() -> TestResult {
    const MIXING: u8 = 24;
    let stage = Stage::new("mixer", 10_000, null_output()?)?;
    run("play 960")?;
    let mixer = audio::started().ok_or("no mixer runs")?;
    let threads = mixer.threads();
    for t in &threads {
        sched::set_base_priority(t, MIXING);
    }
    run(&format!("priority {}", mixer.pid))?;
    for t in &threads {
        check!(t.base_priority() == MIXING, "a thread of the mixer is at {}, not {MIXING}", t.base_priority());
    }
    drop((threads, mixer));
    stage.quit()
}

/// Players killed at each of their steps; the mixer goes on.
fn kill_players_on(output: u32) -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new("mixer", 10_000, output)?;
        run("play 960")?;
        let handles = || audio::started().map_or(0, |m| m.handles.lock().len());
        let before = handles();
        for step in 1..=9 {
            let args = format!("step {step}");
            let p = start(&args)?;
            soon(&args, || stage.step.is_set() || p.has_exited())?;
            stage.step.reset();
            check!(!p.has_exited(), "{args}: ended by itself ({:#x})", p.exit_status() as u32);
            proc::terminate(&p, KILLED);
            check!(proc::wait_exit(&p, 10_000) == Some(KILLED), "{args}: was not killed");
            soon("its stream gone", || audio::counts() == (0, 0))?;
        }
        run("play 9600")?;
        check!(handles() == before, "the mixer had {before} handles, now {}", handles());
        stage.quit()
    })
}

fn audio_players_killed() -> TestResult {
    kill_players_on(null_output()?)
}

/// The mixer killed twice while a program plays: it notices nothing but
/// silence.
fn kill_mixer_on(output: u32) -> TestResult {
    leaves_nothing(|| {
        let stage = Stage::new("mixer", 10_000, output)?;
        let thief = Lent::new()?;
        let mut lent = Vec::new();
        let player = start("play 144000")?;
        let mut last = 0;
        for _ in 0..2 {
            soon("a mixer", || audio::started().is_some_and(|m| m.pid != last))?;
            sched::sleep_ms(500);
            let m = audio::started().ok_or("the mixer went")?;
            last = m.pid;
            // Somebody else has its devices' handles: of no use to them,
            // and in nobody's way.
            let handle = |h: u64| m.handles.lock().get(h * 4);
            lent.extend((1..=100).filter_map(handle).filter(|o| matches!(o, Object::Audio(_))));
            for o in &lent {
                let Object::Audio(h) = o else { continue };
                check!(audio::ioctl(h, &thief.process, abi::STOP, &[], &mut []) == Err(nt::ACCESS_DENIED), "a device of the mixer's obeys another process");
            }
            proc::terminate(&m, KILLED);
            check!(proc::wait_exit(&m, 10_000) == Some(KILLED), "the mixer was not killed");
        }
        passed(&player, "play 144000")?;
        check!(audio::started().is_some_and(|m| m.pid != last), "no new mixer");
        check!(lent.len() == 4, "{} handles of two mixers' two devices", lent.len());
        drop(lent);
        stage.quit()
    })
}

fn audio_mixer_killed_and_replaced() -> TestResult {
    kill_mixer_on(null_output()?)
}

fn audio_mixer_that_never_comes() -> TestResult {
    let output = null_output()?;
    let p = Lent::new()?;
    let bad = |e| format!("{}", nt::name(e));
    let start = |s: &Handle| p.call::<Nothing, Nothing>(s, abi::START, &Nothing).map(|_| ());
    let (s, _, event) = p.stream().map_err(bad)?;
    // Not there; there but never opening the device.
    {
        let _stage = Stage::new("hang", 300, output)?;
        check!(start(&s) == Err(nt::DEVICE_NOT_READY), "START without a mixer");
        check!(p.state(&s)? == abi::STOPPED, "a stream that could not start is not stopped");
        audio::set_program(Program { name: "none.exe", args: "", limit_ms: 300 });
        check!(start(&s) == Err(nt::DEVICE_NOT_READY), "START with no such mixer");
    }
    // One that dies whenever it is started: given up after a few times.
    // (START may have seen it alive.)
    {
        let _stage = Stage::new("die", 10_000, output)?;
        let started = start(&s);
        check!(matches!(started, Ok(()) | Err(nt::DEVICE_NOT_READY)), "START with a dying mixer: {started:?}");
        if started.is_ok() {
            let mut last = Ok(0);
            soon("the stream to be lost", || {
                last = p.state(&s);
                last != Ok(abi::RUNNING)
            })?;
            check!(last == Ok(abi::LOST), "the stream is {last:?}, not lost");
            check!(event.is_set(), "a lost stream's program was not woken");
        }
    }
    // A good one again: the next START brings it, and a lost stream plays on.
    let stage = Stage::new("mixer", 10_000, output)?;
    let (other, _, _) = p.stream().map_err(bad)?;
    start(&other).map_err(bad)?;
    start(&s).map_err(bad)?;
    check!(p.state(&s)? == abi::RUNNING && p.state(&other)? == abi::RUNNING, "not running with a mixer there");
    event.reset();
    soon("a period", || event.is_set())?;
    drop((s, other));
    stage.quit()
}

/// Programs that keep every processor busy at the highest priority they can
/// have do not keep the mixer from starting.
fn audio_mixer_starts_under_load() -> TestResult {
    /// A thread that waits is helped after four seconds; less must do.
    const LIMIT_MS: u32 = 3_500;
    let output = null_output()?;
    let result = Arc::new(SpinLock::new(Ok(())));
    let r = result.clone();
    // The test's own thread is above them.
    sched::spawn_with("driver", 28, None, move || {
        let v = start_under_load(output, LIMIT_MS);
        *r.lock() = v;
    })
    .join();
    core::mem::replace(&mut *result.lock(), Ok(()))
}

fn start_under_load(output: u32, limit_ms: u32) -> TestResult {
    // Loaded once before, so that only the start itself is timed.
    let stage = Stage::new("mixer", 10_000, output)?;
    let p = Lent::new()?;
    let bad = |e| format!("{}", nt::name(e));
    let (s, _, _) = p.stream().map_err(bad)?;
    let start = |s: &Handle| p.call::<Nothing, Nothing>(s, abi::START, &Nothing).map(|_| ());
    start(&s).map_err(bad)?;
    p.call::<Nothing, Nothing>(&s, abi::STOP, &Nothing).map_err(bad)?;
    stage.quit()?;
    drop(stage);

    let stage = Stage::new("mixer", limit_ms, output)?;
    let done = Arc::new(AtomicBool::new(false));
    let hogs: Vec<_> = (0..2 * percpu::online_count())
        .map(|_| {
            let done = done.clone();
            sched::spawn_with("hog", 15, None, move || {
                while !done.load(Ordering::Relaxed) {
                    core::hint::spin_loop();
                }
            })
        })
        .collect();
    let started = start(&s);
    done.store(true, Ordering::Relaxed);
    for h in hogs {
        h.join();
    }
    started.map_err(|e| format!("START while every processor is busy: {}", nt::name(e)))?;
    drop(s);
    stage.quit()
}

fn audio_stream_limit() -> TestResult {
    let stage = Stage::new("mixer", 10_000, null_output()?)?;
    leaves_nothing(|| run("limit"))?;
    stage.quit()
}

fn audio_handles_in_every_order() -> TestResult {
    let output = null_output()?;
    {
        let _stage = Stage::new("hang", 300, output)?;
        leaves_nothing(|| run("renders"))?;
    }
    leaves_nothing(|| {
        let stage = Stage::new("mixer", 10_000, output)?;
        run("orders")?;
        stage.quit()
    })
}

fn audio_on_the_hda_card() -> TestResult {
    let Some(card) = audio::outputs().into_iter().find(|o| o.kind != abi::KIND_NULL) else {
        check!(!fwcfg::has_flag("opos.sound"), "the harness gave a sound card and there is none");
        kprintln!("  (no sound card: nothing to test)");
        return Ok(());
    };
    play_on(card.id)?;
    kill_players_on(card.id)?;
    kill_mixer_on(card.id)
}
