//! The sound step: OpOS plays into QEMU's sound card, whose samples QEMU
//! writes to a WAV file, and the harness checks what came out. No run
//! touches the host's speakers (`cargo xtask run --sound` is a person's).
//!
//! Each piece of Phase 7 that plays has a file here with its scenarios
//! ([`FILES`]) and adds nothing elsewhere. A scenario is one boot of OpOS:
//!
//! ```ignore
//! // xtask/src/sound/winmm.rs; the program is audio/tests/sound/waveplay.c
//! pub fn scenarios() -> Vec<Scenario> {
//!     vec![Scenario {
//!         programs: &["waveplay"],
//!         expect: &["waveplay: done"],
//!         ..Scenario::new("waveout", Opos::Shell(&[Do::Run("{waveplay} 7 48000")]), |rec, log| {
//!             let at = rec.find_exact(&seeded(7, 96_000)).ok_or("the samples are not in the WAV")?;
//!             Ok(vec![format!("96000 samples found at frame {at}; {}", log.after("glitches ").unwrap_or("none"))])
//!         })
//!     }]
//! }
//! ```
//!
//! * [`Opos::Shell`] boots as a person would and works the kernel's shell:
//!   programs, the desktop (`Do::Type("run opcomp")`), keys and the mouse.
//! * [`Opos::KernelTests`] runs kernel self-tests by name, with `opos.sound`
//!   on the kernel's command line: a test that needs the sound card asks
//!   for that flag, as the USB tests ask for `opos.usb`.
//! * `programs` are C or C++ files of [`SOURCES`], built with the first
//!   toolchain found and put on a disk; `{name}` in a command is its path.
//!   They run in OpOS only, so they may play what they like.
//! * `files` are put beside them: WAV files to play ([`wav_file`]), with
//!   `{name}` for their path too.
//! * What the guest asks for with `OPOS-INJECT` lines is injected, and its
//!   `OPOS-USBPEER` questions about the harness's controllers are answered.
//! * What was heard with a gap is the host's fault only if the mixer says so:
//!   when the card stops it writes how many interrupts came late and how
//!   many periods it missed itself, and [`blame`] goes by that. With the
//!   host at fault ([`host_stall`]) the scenario is played again, three
//!   times at most; with nothing proved ([`unproven`]) once ([`three_times`]).
//!
//! `cargo xtask sound` runs the step; `OPOS_SOUND_ONLY=winmm,record/empty`
//! narrows it to files or single scenarios, `OPOS_SOUND_MACHINES=N` sets how
//! many machines run at once. Each scenario leaves `<file>-<name>.wav` and
//! `<file>-<name>.log` in `build/sound`.

mod arcade;
mod desktop;
mod dsound;
pub mod events;
mod long;
mod mixer;
mod players;
pub mod record;
pub mod silent;
mod wasapi;
mod winmm;
mod xaudio2;

use crate::qemu::{self, Qemu, Qmp, Session};
use crate::usbpeer::{self, Pads};
use crate::{ctests, par};
pub use record::Recording;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::str::FromStr;
use std::time::{Duration, Instant};

/// The files with scenarios: name, the piece that owns it, its scenarios.
pub type Files = &'static [(&'static str, u32, fn() -> Vec<Scenario>)];

/// A step made of scenarios: this one, or the controllers' ([`crate::pads`]).
pub struct Suite {
    /// The step's name and its folder in `build`; `OPOS_<NAME>_ONLY` and
    /// `OPOS_<NAME>_MACHINES` are its environment variables.
    pub name: &'static str,
    /// What its scenarios are, for the heading.
    pub what: &'static str,
    pub files: Files,
}

impl Suite {
    fn variable(&self, what: &str) -> String {
        format!("OPOS_{}_{what}", self.name.to_uppercase())
    }
}

/// The sound step.
pub const SOUND: Suite = Suite { name: "sound", what: "recorded from QEMU's sound card", files: FILES };

const FILES: Files = &[
    ("record", 4, record::scenarios),
    ("mixer", 6, mixer::scenarios),
    ("wasapi", 14, wasapi::scenarios),
    ("winmm", 15, winmm::scenarios),
    ("dsound", 16, dsound::scenarios),
    ("xaudio2", 18, xaudio2::scenarios),
    ("desktop", 19, desktop::scenarios),
    ("events", 20, events::scenarios),
    ("arcade", 21, arcade::scenarios),
    ("players", 21, players::scenarios),
    ("long", 21, long::scenarios),
];

/// Where a scenario's programs are looked for, in this order.
const SOURCES: &[&str] = &["audio/tests/sound", "audio/tests/apps", "input/tests", "desktop/tests/apps", "win/tests/c"];

/// Machines at once, by default: few, as a busy host makes gaps.
const MACHINES: usize = 3;

/// The sound card of a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Until pieces 4 and 5 have scenarios for each.
pub enum Card {
    /// `ich9-intel-hda` (8086:293e).
    Ich9,
    /// `intel-hda` (8086:2668).
    Intel,
    /// No sound card: the recording is empty.
    None,
}

/// How a scenario runs OpOS.
#[allow(dead_code)] // Until piece 4 has kernel tests that play.
pub enum Opos {
    /// Kernel self-tests by name (`kernel/src/tests`); all must pass.
    KernelTests(&'static [&'static str]),
    /// A normal boot, then these steps at the kernel's shell.
    Shell(&'static [Do]),
}

/// One step at the kernel's shell.
#[allow(dead_code)] // Until the pieces' scenarios use them all.
pub enum Do {
    /// Runs a program with its arguments; it must end with exit code 0.
    Run(&'static str),
    /// Types a line and goes on at once (`run opcomp`: the desktop).
    Type(&'static str),
    /// Waits for a line with this text after those already waited for.
    Wait(&'static str),
    /// Injects input: [`Qmp::inject`]'s specs, `key:volumeup` for one, or
    /// a controller's (`pad0:a:down`, [`crate::usbpeer`]).
    Inject(&'static str),
    /// Lets the machine run for so many milliseconds.
    Rest(u64),
}

/// What a check returns: lines for the report, or what is wrong.
pub type Check = fn(&Recording, &Log) -> Result<Vec<String>, String>;

/// One boot of OpOS and what must be heard.
pub struct Scenario {
    pub name: &'static str,
    pub opos: Opos,
    pub card: Card,
    /// The WAV's rate. QEMU resamples other streams to it, so an exact
    /// check plays at this rate.
    pub rate: u32,
    /// Programs to build and put on the machine's disk.
    pub programs: &'static [&'static str],
    /// Files to put beside them: a name and what makes the contents.
    pub files: &'static [(&'static str, fn() -> Vec<u8>)],
    /// More words for the kernel's command line.
    pub cmdline: &'static str,
    /// More arguments for QEMU.
    pub qemu: &'static [&'static str],
    /// The harness plays USB controllers ([`crate::usbpeer`]).
    pub pads: bool,
    /// Text that must be in the serial log.
    pub expect: &'static [&'static str],
    /// How long it may take after the boot.
    pub seconds: u64,
    pub check: Check,
}

impl Scenario {
    /// A scenario on `ich9-intel-hda` at 48 kHz, of two minutes at most.
    pub fn new(name: &'static str, opos: Opos, check: Check) -> Scenario {
        Scenario { name, opos, card: Card::Ich9, rate: 48_000, programs: &[], files: &[], cmdline: "", qemu: &[], pads: false, expect: &[], seconds: 120, check }
    }
}

/// The serial log of a run.
pub struct Log {
    pub lines: Vec<String>,
}

#[allow(dead_code)] // Until the pieces' checks use them.
impl Log {
    pub fn has(&self, text: &str) -> bool {
        self.lines.iter().any(|l| l.contains(text))
    }

    /// What follows `text` on the first line that has it.
    pub fn after(&self, text: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| l.split_once(text)).map(|(_, rest)| rest.trim())
    }

    /// The numbers behind `key=` on every line with `text`.
    pub fn figures<T: FromStr>(&self, text: &str, key: &str) -> Vec<T> {
        let words = self.lines.iter().filter_map(|l| l.split_once(text)).flat_map(|(_, rest)| rest.split([' ', ',']));
        words.filter_map(|w| w.trim().strip_prefix(key)?.strip_prefix('=')?.parse().ok()).collect()
    }
}

const HOST_STALL: &str = "OPOS-HOST-STALL: ";
const UNPROVEN: &str = "OPOS-UNPROVEN: ";

/// The error of a check that blames the host: it stalled and QEMU's sound
/// card, which runs on the machine's clock, left a gap.
pub fn host_stall(what: &str) -> String {
    format!("{HOST_STALL}{what}")
}

/// The error of a check that found something late, with nothing to say
/// whether OpOS or a busy host was.
pub fn unproven(what: &str) -> String {
    format!("{UNPROVEN}{what}")
}

/// Runs `attempt` (given 1, 2, 3) until it does not end with a
/// [`host_stall`], three times at most, or with an [`unproven`] error,
/// twice at most. Any other error stands at once: a failure of OpOS is
/// never tried again.
pub fn three_times<T>(mut attempt: impl FnMut(u32) -> Result<T, String>) -> Result<T, String> {
    let (mut before, mut open) = (Vec::new(), 0);
    for n in 1..=3 {
        let e = match attempt(n) {
            Err(e) => e,
            done => return done,
        };
        if let Some(what) = e.strip_prefix(HOST_STALL) {
            before.push(format!("the host stalled: {what}"));
        } else if let Some(what) = e.strip_prefix(UNPROVEN) {
            before.push(what.to_string());
            open += 1;
            if open == 2 {
                break;
            }
        } else {
            return Err(e);
        }
    }
    Err(format!("played {} times: {}", before.len(), before.join("; ")))
}

/// What the mixer writes when the card stops, ten seconds after the last
/// sound or when another output is chosen.
pub const STOPPED: &str = "audiodg: stopped after";
/// Stops the card at once, for the line above; the program `cardstop` must
/// be on the disk. (Typed, not run: the line comes before the program ends.)
pub const STOP_CARD: Do = Do::Type("run {cardstop}");

/// A check's result with the blame put where the mixer's count says it
/// belongs. Late interrupts are the host's, and excuse what is wrong. The
/// periods the mixer missed itself are a failure even if every sample is
/// right; with late interrupts as well they may still be the host's, which
/// stalls the mixer after an interrupt as it does before one.
/// Whatever fails names the first faults the mixer told of.
pub fn blame(log: &Log, found: Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    // "period=7 to=9 stream=2 starved=960": a stream whose program was late.
    let faults: Vec<&str> = log.lines.iter().filter_map(|l| l.split_once("audiodg: fault ")).map(|(_, f)| f.trim()).take(10).collect();
    judged(log, found).map_err(|e| if faults.is_empty() { e } else { format!("{e} (the mixer's faults: {})", faults.join("; ")) })
}

fn judged(log: &Log, found: Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let (host, own): (Vec<u64>, Vec<u64>) = (log.figures(STOPPED, "host"), log.figures(STOPPED, "own"));
    let heard = match &found {
        Ok(_) => "all the samples are right all the same",
        Err(e) => e.strip_prefix(UNPROVEN).unwrap_or(e),
    };
    if host.is_empty() || host.len() != own.len() {
        return Err(format!("audiodg.exe did not say which periods were missed; {heard}"));
    }
    match (host.iter().sum::<u64>(), own.iter().sum::<u64>()) {
        (0, 0) => found,
        (0, own) => Err(format!("OpOS itself was late for {own} periods: {heard}")),
        (_, 0) if found.is_ok() => found,
        (host, 0) => Err(host_stall(&format!("{host} interrupts came late; {heard}"))),
        (host, own) => Err(unproven(&format!("{host} interrupts came late, and the mixer for {own} periods; {heard}"))),
    }
}

/// A WAV file of 16-bit PCM `samples`, `channels` of them a frame.
pub fn wav_file(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let (frame, bytes) = (channels * 2, samples.len() as u32 * 2);
    let mut f = b"RIFF".to_vec();
    f.extend((36 + bytes).to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(16u32.to_le_bytes());
    f.extend([1u16, channels].iter().flat_map(|v| v.to_le_bytes()));
    f.extend([rate, rate * u32::from(frame)].iter().flat_map(|v| v.to_le_bytes()));
    f.extend([frame, 16].iter().flat_map(|v| v.to_le_bytes()));
    f.extend(b"data");
    f.extend(bytes.to_le_bytes());
    f.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    f
}

/// QEMU's arguments for sound card `card` recorded to `wav` at `rate`.
/// With `mixer=off` the codec's amplifiers leave the samples alone.
fn card_args(card: Card, rate: u32, wav: &Path) -> Vec<String> {
    let controller = match card {
        Card::Ich9 => "ich9-intel-hda",
        Card::Intel => "intel-hda",
        Card::None => return Vec::new(),
    };
    let audiodev = format!("wav,id=snd,path={},out.frequency={rate},out.channels=2,out.format=s16", wav.display());
    ["-audiodev", &audiodev, "-device", &format!("{controller},id=hda"), "-device", "hda-output,bus=hda.0,audiodev=snd,mixer=off"].map(String::from).to_vec()
}

/// QEMU's arguments for the sound card of `cargo xtask run`: on the host's
/// speakers when the person asked for it (`--sound`), else on nothing.
pub fn run_args(speakers: bool) -> Vec<String> {
    let backend = match speakers {
        false => "none",
        true if cfg!(windows) => "dsound",
        true if cfg!(target_os = "macos") => "coreaudio",
        true => "pa",
    };
    ["-audiodev", &format!("{backend},id=snd"), "-device", "ich9-intel-hda,id=hda", "-device", "hda-output,bus=hda.0,audiodev=snd"].map(String::from).to_vec()
}

/// A program on a scenario's disk: its file name and contents.
type Program = (String, Vec<u8>);

/// How one scenario ended.
enum Outcome {
    /// Its lines for the report.
    Passed(Vec<String>),
    /// The PC has no C compiler for its programs.
    NotRun,
    Failed(String),
}

impl From<Result<Vec<String>, String>> for Outcome {
    fn from(r: Result<Vec<String>, String>) -> Outcome {
        match r {
            Ok(lines) => Outcome::Passed(lines),
            Err(e) => Outcome::Failed(e),
        }
    }
}

/// The scenarios `only` names (`file` or `file/name`, commas between; all
/// without it), each with its full name.
fn chosen(suite: &Suite, only: Option<&str>) -> Result<Vec<(String, Scenario)>, String> {
    let mut all = Vec::new();
    for (file, piece, scenarios) in suite.files {
        for s in scenarios() {
            let name = format!("{file}/{}", s.name);
            if all.iter().any(|(n, _)| *n == name) {
                return Err(format!("two {} scenarios are called {name} (piece {piece})", suite.name));
            }
            all.push((name, s));
        }
    }
    let Some(only) = only else { return Ok(all) };
    let only: Vec<&str> = only.split(',').map(str::trim).filter(|o| !o.is_empty()).collect();
    let named = |name: &str, o: &str| name == o || name.split_once('/').is_some_and(|(file, _)| file == o);
    if let Some(o) = only.iter().find(|o| !suite.files.iter().any(|f| f.0 == **o) && !all.iter().any(|(n, _)| n == **o)) {
        return Err(format!("{}: no file or scenario {o:?} (files: {})", suite.variable("ONLY"), suite.files.iter().map(|f| f.0).collect::<Vec<_>>().join(", ")));
    }
    all.retain(|(n, _)| only.iter().any(|o| named(n, o)));
    Ok(all)
}

/// The step `suite` on `iso`; `dir` is the build folder; `one_by_one` runs one
/// machine at a time. Returns the report's lines.
pub fn step(suite: &Suite, q: &Qemu, iso: &Path, dir: &Path, one_by_one: bool) -> Result<String, String> {
    let scenarios = chosen(suite, env::var(suite.variable("ONLY")).ok().filter(|o| !o.is_empty()).as_deref())?;
    let machines = env::var(suite.variable("MACHINES")).ok().and_then(|v| v.parse().ok()).unwrap_or(if one_by_one { 1 } else { MACHINES }).max(1);
    crate::step(&format!("The {} step: {} scenarios {}, {machines} at once", suite.name, scenarios.len(), suite.what));
    let dir = dir.join(suite.name);
    fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let programs = build_programs(&scenarios, &dir.join("programs"))?;

    let outcomes = par::map(&scenarios, machines, |(name, s)| {
        let t0 = Instant::now();
        let outcome = if s.programs.iter().any(|p| !programs.contains_key(p)) {
            Outcome::NotRun
        } else {
            let mut before = Vec::new();
            let played = three_times(|n| {
                if n > 1 {
                    println!("    {name}: played again, attempt {n}");
                }
                play(q, iso, &dir, name, s, &programs).inspect_err(|e| before.push(format!("played again after {e}")))
            });
            // The report says what a scenario that passed did before.
            Outcome::from(played.map(|lines| [before, lines].concat()))
        };
        let how = match &outcome {
            Outcome::Passed(_) => "passed".to_string(),
            Outcome::NotRun => "not run: no C compiler on this PC".to_string(),
            Outcome::Failed(why) => format!("FAILED: {why}"),
        };
        println!("    {name}: {how} ({:.1} s)", t0.elapsed().as_secs_f64());
        outcome
    });

    let (mut passed, mut lines, mut not_run, mut failed) = (0, String::new(), String::new(), Vec::new());
    for ((name, _), outcome) in scenarios.iter().zip(outcomes) {
        match outcome {
            Outcome::Passed(report) => {
                passed += 1;
                report.iter().for_each(|l| lines.push_str(&format!("  {name}: {l}\n")));
            }
            Outcome::NotRun => not_run.push_str(&format!("  {name}: not run, as this PC has no C compiler (MSVC or MinGW)\n")),
            Outcome::Failed(why) => failed.push(format!("\n  {name}: {why}")),
        }
    }
    if !failed.is_empty() {
        return Err(format!("{} of {} {} scenarios failed (recordings and logs in {}):{}", failed.len(), scenarios.len(), suite.name, dir.display(), failed.concat()));
    }
    Ok(format!("{}: {passed} of {} scenarios passed\n{lines}{not_run}", suite.name, scenarios.len()))
}

/// Builds the programs of `scenarios`, each once. Without a compiler on the
/// host the map is empty.
fn build_programs(scenarios: &[(String, Scenario)], out: &Path) -> Result<BTreeMap<&'static str, Program>, String> {
    let mut built = BTreeMap::new();
    let names: BTreeSet<&'static str> = scenarios.iter().flat_map(|(_, s)| s.programs.iter().copied()).collect();
    for name in names {
        let src = SOURCES
            .iter()
            .map(|d| crate::root().join(d))
            .find(|d| ["c", "cpp"].iter().any(|e| d.join(format!("{name}.{e}")).is_file()))
            .ok_or(format!("no program {name}.c or .cpp in {}", SOURCES.join(", ")))?;
        if let Some(program) = ctests::build_program(&src, name, out)? {
            built.insert(name, program);
        }
    }
    Ok(built)
}

/// Boots OpOS once for `s`, records it and checks the recording.
fn play(q: &Qemu, iso: &Path, dir: &Path, name: &str, s: &Scenario, programs: &BTreeMap<&str, Program>) -> Result<Vec<String>, String> {
    let file = name.replace('/', "-");
    let wav = dir.join(format!("{file}.wav"));
    let _ = fs::remove_file(&wav);
    let mut disks = Vec::new();
    let mut files: Vec<Program> = s.programs.iter().filter_map(|p| programs.get(p).cloned()).collect();
    files.extend(s.files.iter().map(|(name, make)| (name.to_string(), make())));
    if !files.is_empty() {
        let path = dir.join(format!("{file}.img"));
        ctests::make_disk(&path, &files)?;
        disks.push(qemu::Disk { path, bus: qemu::Bus::Nvme });
    }
    let mut cmdline = String::from(if s.card == Card::None { "" } else { "opos.sound" });
    match s.opos {
        Opos::KernelTests(tests) => cmdline.push_str(&format!(" opos.test opos.fakes opos.inject opos.only={}", tests.join("+"))),
        // Programs may inject controllers (kernel/src/pads.rs).
        Opos::Shell(_) => cmdline.push_str(" opos.fakes"),
    }
    let cmdline = format!("{cmdline} {}", s.cmdline).trim().to_string();
    let port = qemu::free_port()?;
    let mut cmd = q.command(&qemu::Machine {
        iso: Some(iso.to_path_buf()),
        disks,
        memory_mb: crate::TEST_MEMORY_MB,
        cpus: crate::TEST_CPUS,
        headless: true,
        scratch_disks: true,
        cmdline: Some(cmdline).filter(|c| !c.is_empty()),
        // The kernel's self-tests end QEMU through that device: here the
        // harness does, with QMP.
        debug_exit: false,
        monitor_port: None,
        qmp_port: Some(port),
        vars: dir.join(format!("{file}-vars.fd")),
        ..Default::default()
    })?;
    cmd.args(card_args(s.card, s.rate, &wav)).args(s.qemu);
    let pads = if s.pads { Some(Pads::listen()?) } else { None };
    if let Some(p) = &pads {
        cmd.args(qemu::usb_args()).args(p.qemu_args());
    }

    before_other_programs(&mut cmd);
    let mut session = Session::start(cmd, None, false)?;
    let ran = Qmp::connect(port).and_then(|qmp| {
        let mut guest = Guest { s: &mut session, qmp, pads: pads.as_ref(), seen: 0, end: Instant::now() + BOOT };
        guest.run(s, programs)?;
        guest.quit()
    });
    let (lines, stderr) = session.finish();
    let log = Log { lines };
    crate::write(&dir.join(format!("{file}.log")), log.lines.join("\n").as_bytes())?;
    ran.map_err(|e| if stderr.trim().is_empty() { e } else { format!("{e}\nqemu stderr:\n{}", stderr.trim()) })?;

    if let Some(text) = s.expect.iter().find(|t| !log.has(t)) {
        return Err(format!("the serial log has no {text:?}"));
    }
    let recording = if s.card == Card::None { Recording { channels: 2, rate: s.rate, samples: Vec::new() } } else { Recording::read(&wav)? };
    let mut report = (s.check)(&recording, &log)?;
    report.extend(log.lines.iter().filter_map(|l| l.split_once("OPOS-METRIC ")).map(|(_, m)| format!("OPOS-METRIC {m}")));
    Ok(report)
}

/// Whether `line` is the shell's, about a program that did not end with 0.
fn ended_badly(line: &str) -> bool {
    line.contains("OPOS-RUN ") && !line.contains(" exit=0x00000000")
}

/// Whether the kernel's `result` says that each of `tests` ran and passed: one
/// whose name it does not know it leaves out.
fn all_passed(tests: &[&str], result: &str) -> Result<(), String> {
    let count = |key| crate::parse_kv(result, key);
    if (count("pass"), count("fail")) == (Some(tests.len() as u64), Some(0)) {
        return Ok(());
    }
    Err(format!("the kernel's tests ({} by name): {}", tests.len(), result.trim()))
}

/// A machine that is recorded runs before what else keeps the PC busy
/// (compilers, other machines): each time the host holds it up is a gap.
fn before_other_programs(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;
        std::os::windows::process::CommandExt::creation_flags(cmd, ABOVE_NORMAL_PRIORITY_CLASS);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// How long a boot may take.
const BOOT: Duration = Duration::from_secs(90);

/// A running OpOS, driven over its serial port and QMP.
struct Guest<'a> {
    s: &'a mut Session,
    qmp: Qmp,
    pads: Option<&'a Pads>,
    /// The lines of the log already looked at.
    seen: usize,
    end: Instant,
}

impl Guest<'_> {
    fn run(&mut self, s: &Scenario, programs: &BTreeMap<&str, Program>) -> Result<(), String> {
        let limit = Duration::from_secs(s.seconds);
        let steps = match s.opos {
            Opos::KernelTests(tests) => {
                self.wait("OPOS-TEST-BEGIN")?;
                self.end = Instant::now() + limit;
                let result = self.wait("OPOS-TEST-RESULT")?;
                return all_passed(tests, &result);
            }
            Opos::Shell(steps) => steps,
        };
        self.wait("OPOS-SHELL-READY")?;
        self.end = Instant::now() + limit;
        let mut paths = Vec::new();
        if !s.programs.is_empty() || !s.files.is_empty() {
            let disk = self.s.lines.iter().find(|l| l.contains("\"OPOS-CTEST\"")).and_then(|l| l.split_whitespace().next()).ok_or("the programs' disk was not mounted")?;
            paths.extend(s.programs.iter().filter_map(|p| Some((format!("{{{p}}}"), format!("{disk}\\ctests\\{}", programs.get(p)?.0)))));
            paths.extend(s.files.iter().map(|(name, _)| (format!("{{{name}}}"), format!("{disk}\\ctests\\{name}"))));
        }
        let line = |text: &str| paths.iter().fold(text.to_string(), |t, (name, path)| t.replace(name, path)) + "\n";
        for step in steps {
            match step {
                Do::Run(program) => {
                    self.s.send_serial(&format!("run {}", line(program)))?;
                    let ended = self.wait_any(&["OPOS-RUN ", "cannot start ", " is still running after "])?;
                    if !ended.contains("OPOS-RUN ") {
                        return Err(format!("`run {program}`: {}", ended.trim()));
                    }
                }
                Do::Type(text) => self.s.send_serial(&line(text))?,
                Do::Wait(text) => self.wait(text).map(|_| ())?,
                Do::Inject(spec) => self.inject(spec)?,
                Do::Rest(ms) => {
                    let until = Instant::now() + Duration::from_millis(*ms);
                    while self.next(until)?.is_some() {}
                }
            }
        }
        Ok(())
    }

    fn wait(&mut self, text: &str) -> Result<String, String> {
        self.wait_any(&[text])
    }

    /// The next line with one of `texts`.
    fn wait_any(&mut self, texts: &[&str]) -> Result<String, String> {
        while let Some(line) = self.next(self.end)? {
            if texts.iter().any(|t| line.contains(t)) {
                return Ok(line);
            }
        }
        Err(format!("no {:?} in time (or QEMU ended); the last line is {:?}", texts[0], self.s.lines.last().map_or("", |l| l.trim())))
    }

    /// The next line of the log, waited for until `end`. What it asks of
    /// the harness is done here; a panic is an error, and so is the end of a
    /// program with an exit code but 0, whether it was waited for or not.
    fn next(&mut self, end: Instant) -> Result<Option<String>, String> {
        if self.seen == self.s.lines.len() && self.s.wait_for(|_| true, end.saturating_duration_since(Instant::now())).is_none() {
            return Ok(None);
        }
        let line = self.s.lines[self.seen].clone();
        self.seen += 1;
        if line.contains("KERNEL PANIC") {
            // The message and the backtrace follow.
            self.s.wait_for(|_| false, Duration::from_secs(3));
            return Err("OpOS panicked".into());
        }
        if ended_badly(&line) {
            return Err(format!("a program failed: {}", line.trim()));
        }
        if let Some((_, spec)) = line.split_once("OPOS-INJECT ") {
            self.inject(spec.trim())?;
        }
        if let Some(question) = usbpeer::parse_question(&line) {
            let pads = self.pads.ok_or(format!("the guest asks {question:?}, but the scenario has no USB pads"))?;
            self.s.send_serial(&format!("{}\n", pads.answer(question)?))?;
        }
        Ok(Some(line))
    }

    /// `spec` for the harness's controllers or for QEMU.
    fn inject(&mut self, spec: &str) -> Result<(), String> {
        let done = match self.pads {
            Some(p) if Pads::takes(spec) => p.inject(spec),
            _ => self.qmp.inject(spec),
        };
        done.map_err(|e| format!("injecting {spec:?}: {e}"))
    }

    /// Ends QEMU with QMP's `quit`: killed, it would lose the end of the
    /// recording ([`Recording::read`]).
    fn quit(&mut self) -> Result<(), String> {
        self.qmp.execute("quit", "{}")?;
        match self.s.wait_exit(Duration::from_secs(20)).map(|s| s.code()) {
            Some(Some(0)) => Ok(()),
            other => Err(format!("QEMU did not end cleanly after `quit` ({other:?}): the recording may lack its end")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenarios_are_chosen_by_file_and_name() {
        let names = |only: Option<&str>| chosen(&SOUND, only).map(|v| v.into_iter().map(|(n, _)| n).collect::<Vec<_>>());
        let all = names(None).unwrap();
        assert!(all.contains(&"record/empty".to_string()));
        assert_eq!(names(Some("record/empty")).unwrap(), ["record/empty"]);
        assert!(names(Some("record, record/empty")).unwrap().iter().all(|n| n.starts_with("record/")));
        assert!(names(Some("recorder")).is_err());
        // The controllers' step has files of its own.
        assert!(chosen(&crate::pads::PADS, None).is_ok() && chosen(&crate::pads::PADS, Some("usb")).is_ok());
        assert!(chosen(&crate::pads::PADS, Some("record")).is_err_and(|e| e.starts_with("OPOS_PADS_ONLY: ")));
    }

    #[test]
    fn only_a_stalled_host_is_tried_again() {
        let mut runs = 0;
        let ends = |runs: &mut u32, ends: [Result<u32, String>; 3]| {
            *runs = 0;
            three_times(|n| {
                *runs += 1;
                ends[n as usize - 1].clone()
            })
        };
        let stall = || Err(host_stall("a gap of 480 frames"));
        assert_eq!(ends(&mut runs, [stall(), Ok(7), Ok(8)]), Ok(7));
        assert_eq!(runs, 2);
        assert_eq!(ends(&mut runs, [Err("wrong samples".into()), Ok(7), Ok(8)]), Err("wrong samples".into()));
        assert_eq!(runs, 1);
        assert!(ends(&mut runs, [stall(), stall(), stall()]).unwrap_err().starts_with("played 3 times: the host stalled: a gap"));
        assert_eq!(runs, 3);
        // With nothing proved it is played once more, and no more.
        let open = || Err(unproven("a gap"));
        assert_eq!(ends(&mut runs, [open(), Ok(7), Ok(8)]), Ok(7));
        assert_eq!(ends(&mut runs, [open(), open(), Ok(8)]), Err("played 2 times: a gap; a gap".into()));
        assert_eq!(runs, 2);
        assert!(ends(&mut runs, [open(), stall(), open()]).is_err());
        assert_eq!(runs, 3);
    }

    #[test]
    fn the_mixers_count_says_whose_fault_it_was() {
        let log = |lines: &[&str]| Log { lines: lines.iter().map(|l| l.to_string()).collect() };
        let missed = |host: u32, own: u32| log(&[&format!("[audiodg.exe:76] {STOPPED} 1300 passes, missed host={host} own={own}")]);
        let (good, bad, gap) = (|| Ok(vec!["exact".to_string()]), || Err("wrong".to_string()), || Err(unproven("a gap")));
        assert_eq!(blame(&missed(0, 0), good()), good());
        assert_eq!(blame(&missed(0, 0), bad()), bad());
        assert_eq!(blame(&missed(0, 0), gap()), gap());
        // The host may stall where nothing was playing.
        assert_eq!(blame(&missed(2, 0), good()), good());
        assert_eq!(blame(&missed(2, 0), bad()), Err(host_stall("2 interrupts came late; wrong")));
        assert_eq!(blame(&missed(2, 0), gap()), Err(host_stall("2 interrupts came late; a gap")));
        for found in [good(), bad(), gap()] {
            assert!(blame(&missed(0, 1), found.clone()).unwrap_err().starts_with("OpOS itself was late for 1"));
            assert!(blame(&missed(5, 1), found.clone()).unwrap_err().starts_with(&unproven("5 interrupts came late, and the mixer for 1")));
            assert!(blame(&log(&[]), found).unwrap_err().starts_with("audiodg.exe did not say"));
        }
        // Two stops: either one counts.
        let twice = log(&[&format!("{STOPPED} 9 passes, missed host=0 own=1"), &format!("{STOPPED} 9 passes, missed host=0 own=0")]);
        assert!(blame(&twice, good()).is_err());
        let starved = log(&["audiodg: fault period=70 to=71 stream=2 starved=960", &format!("{STOPPED} 9 passes, missed host=0 own=0")]);
        assert_eq!(blame(&starved, good()), good());
        assert_eq!(blame(&starved, bad()), Err("wrong (the mixer's faults: period=70 to=71 stream=2 starved=960)".into()));
    }

    /// The desktop's programs are typed and waited for, not run.
    #[test]
    fn a_program_that_fails_is_seen_without_do_run() {
        assert!(ended_badly("OPOS-RUN opcomp.exe exit=0x00000003 STATUS_WAIT_3"));
        assert!(ended_badly("opos> OPOS-RUN opcomp.exe exit=0xc0000005 STATUS_ACCESS_VIOLATION"));
        assert!(!ended_badly("OPOS-RUN opcomp.exe exit=0x00000000 STATUS_SUCCESS"));
        assert!(!ended_badly("process 64 (opcomp.exe) exited: 0x00000003"));
    }

    #[test]
    fn a_kernel_test_that_is_not_there_is_missed() {
        let result = |text: &str| all_passed(&["hda_outputs", "hda_silence"], text);
        assert_eq!(result("OPOS-TEST-RESULT pass=2 fail=0"), Ok(()));
        for bad in ["OPOS-TEST-RESULT pass=1 fail=0", "OPOS-TEST-RESULT pass=1 fail=1", "OPOS-TEST-RESULT pass=2 fail=1", "OPOS-TEST-RESULT"] {
            assert!(result(bad).unwrap_err().contains(bad), "{bad}");
        }
    }

    #[test]
    fn a_wav_file_reads_back() {
        let f = wav_file(44_100, 2, &[1, -2, 3, -4]);
        assert_eq!((f.len(), &f[..4], &f[8..16], &f[36..40]), (52, &b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        let word = |at: usize| u32::from_le_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]]);
        // Lengths, PCM in two channels, the rate, bytes a second.
        assert_eq!((word(4), word(40), word(20), word(24), word(28)), (44, 8, 0x0002_0001, 44_100, 176_400));
        assert_eq!(&f[44..], &[1, 0, 0xFE, 0xFF, 3, 0, 0xFC, 0xFF]);
    }

    #[test]
    fn only_run_with_sound_reaches_the_speakers() {
        let wav = card_args(Card::Intel, 44_100, Path::new("a.wav")).join(" ");
        assert!(wav.starts_with("-audiodev wav,id=snd,path=a.wav,out.frequency=44100") && wav.contains("-device intel-hda,"), "{wav}");
        assert!(card_args(Card::None, 48_000, Path::new("a.wav")).is_empty());
        assert!(run_args(false).contains(&"none,id=snd".to_string()));
        assert!(!run_args(true).contains(&"none,id=snd".to_string()));
    }
}
