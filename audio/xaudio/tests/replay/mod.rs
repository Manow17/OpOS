//! Plays the scenes of `tests/windows` on the engine and writes the log
//! `record.cpp` writes on Windows, line for line.

use opos_audio::Sample;
use opos_xaudio::{Buffer, Effect, Effects, Engine, Error, Event, Filter, Format, Route, Set, Voice};
use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;

/// XAUDIO2_E_INVALID_CALL, the only code XAudio2 refuses these calls with.
const REFUSED: &str = "88960001";

/// What the effects and the player write to.
#[derive(Clone, Default)]
struct Log {
    text: Rc<RefCell<String>>,
    pass: Rc<Cell<i32>>,
}

impl Log {
    fn line(&self, line: &str) {
        let mut text = self.text.borrow_mut();
        text.push_str(line);
        text.push('\n');
    }
}

/// Samples as the bits' hexadecimal digits, equal ones as "bits*count".
fn hex(samples: &[f32]) -> String {
    let mut text = String::new();
    for run in samples.chunk_by(|a, b| a.to_bits() == b.to_bits()) {
        let _ = write!(text, " {:x}", run[0].to_bits());
        if run.len() > 1 {
            let _ = write!(text, "*{}", run.len());
        }
    }
    text
}

/// The program's effects: tap, zero, gain, echo and sum.
struct Noted {
    log: Log,
    name: String,
    kind: String,
    channels: (u32, u32),
    gain: f32,
    before: Option<Vec<f32>>,
}

impl Effect for Noted {
    fn channels(&self) -> (u32, u32) {
        self.channels
    }

    fn lock(&mut self, rate: u32, frames: u32) {
        let (from, into) = self.channels;
        self.before.iter_mut().for_each(|before| *before = vec![0.0; (from * frames) as usize]);
        self.log.line(&format!("x {} lock {} {from} {into} {rate} {frames}", self.log.pass.get(), self.name));
    }

    fn run(&mut self, input: &[f32], sound: bool, out: &mut [f32], on: bool) -> bool {
        let (from, into) = (self.channels.0 as usize, self.channels.1 as usize);
        let frames = input.len() / from;
        let mut line = format!("t {} {} {frames}", self.log.pass.get(), self.name);
        line += if sound { "" } else { " silent" };
        line += if on { "" } else { " off" };
        self.log.line(&(line + &if sound { hex(input) } else { String::new() }));
        if self.kind == "zero" {
            return false;
        }
        if self.kind == "echo" && on {
            let past = self.before.take();
            let had = past.is_some();
            let past = past.unwrap_or_else(|| vec![0.0; input.len()]);
            let now = if sound { input.to_vec() } else { vec![0.0; input.len()] };
            out.iter_mut().zip(now.iter().zip(&past)).for_each(|(out, (now, past))| *out = now + past);
            self.before = sound.then_some(now);
            return sound || had;
        }
        if !sound {
            return false;
        }
        if from == into {
            let gain = if self.kind == "gain" && on { self.gain } else { 1.0 };
            out.iter_mut().zip(input).for_each(|(out, x)| *out = x * gain);
        } else {
            for (out, frame) in out.chunks_exact_mut(into).zip(input.chunks_exact(from)) {
                out.fill(frame.iter().fold(0.0, |sum, x| sum + x));
            }
        }
        true
    }

    fn parameters(&mut self, bytes: &[u8]) {
        if let Ok(bytes) = bytes.try_into() {
            self.gain = f32::from_le_bytes(bytes);
        }
        self.log.line(&format!("x {} param {} {}", self.log.pass.get(), self.name, bytes.len()));
    }
}

/// Sample `i` of a generator, as a 32-bit full-scale integer.
struct Generator<'a> {
    kind: &'a str,
    a: i64,
    b: i64,
    state: u32,
}

impl Generator<'_> {
    fn new(text: &str) -> Generator<'_> {
        let (kind, rest) = text.split_once(':').unwrap_or((text, "0"));
        let mut numbers = rest.split(',').map(|n| n.parse().unwrap());
        let a: i64 = numbers.next().unwrap();
        Generator { kind, a, b: numbers.next().unwrap_or(1 << 30), state: (a as u32).wrapping_mul(2_654_435_761).wrapping_add(1) }
    }

    fn at(&mut self, i: u32) -> i32 {
        match self.kind {
            "noise" => {
                self.state ^= self.state << 13;
                self.state ^= self.state >> 17;
                self.state ^= self.state << 5;
                self.state as i32
            }
            "const" => self.a as i32,
            "imp" => if i64::from(i) == self.a { self.b as i32 } else { 0 },
            "ramp" => u64::from(i).wrapping_mul(self.a as u64) as i32,
            "wave" => {
                let at = i64::from(i) % self.a * 4 * self.b / self.a;
                (if at < self.b { at } else if at < 3 * self.b { 2 * self.b - at } else { at - 4 * self.b }) as i32
            }
            kind => panic!("no generator {kind}"),
        }
    }
}

fn generate(text: &str, sample: Sample, count: u32) -> Vec<u8> {
    let mut generator = Generator::new(text);
    let mut bytes = Vec::new();
    for i in 0..count {
        let value = generator.at(i);
        let whole = value.to_le_bytes();
        match sample {
            Sample::U8 => bytes.push(((value >> 24) + 128) as u8),
            Sample::I16 => bytes.extend(&whole[2..]),
            Sample::I24 => bytes.extend(&whole[1..]),
            Sample::I32 => bytes.extend(whole),
            Sample::F32 => bytes.extend((value as f32 / 2_147_483_648.0).to_le_bytes()),
        }
    }
    bytes
}

struct Named {
    name: String,
    voice: Voice,
    /// A source's channels and samples.
    source: Option<(u32, Sample)>,
    channels: u32,
}

struct Line {
    number: usize,
    when: When,
    text: String,
}

#[derive(PartialEq)]
enum When {
    Before,
    InPass(i32),
    AfterPass(i32),
    /// In the count-th callback of this kind.
    On(String, String, Cell<u32>),
}

struct Player {
    log: Log,
    lines: Vec<Line>,
    names: RefCell<Vec<Named>>,
    /// What buffers point to, until the scene is over.
    memory: RefCell<Vec<Vec<u8>>>,
}

/// A command that XAudio2 refuses: with its code, or as it has no voice.
enum Failed {
    Refused,
    NoVoice,
}

impl From<Error> for Failed {
    fn from(_: Error) -> Failed {
        Failed::Refused
    }
}

fn number<T: std::str::FromStr>(word: &str) -> T {
    word.parse().ok().unwrap_or_else(|| panic!("not a number: {word}"))
}

/// 0x10 or 16.
fn flags(word: &str) -> u32 {
    word.strip_prefix("0x").map_or_else(|| number(word), |hex| u32::from_str_radix(hex, 16).unwrap())
}

impl Player {
    fn voice(&self, name: &str) -> Result<Voice, Failed> {
        self.names.borrow().iter().rev().find(|n| n.name == name).map(|n| n.voice).ok_or(Failed::NoVoice)
    }

    fn effects(&self, words: &[&str], mut channels: u32) -> (Effects, Vec<bool>) {
        let mut effects = Effects::new();
        let mut on = Vec::new();
        for word in words {
            let (name, rest) = word.split_once('=').unwrap();
            let mut parts = rest.split(',');
            let kind = parts.next().unwrap().to_string();
            let from = channels;
            on.push(true);
            for part in parts {
                match part {
                    "off" => *on.last_mut().unwrap() = false,
                    count => channels = number(count),
                }
            }
            let log = self.log.clone();
            effects.push(Box::new(Noted { log, name: name.into(), kind, channels: (from, channels), gain: 1.0, before: None }));
        }
        (effects, on)
    }

    fn routes(&self, words: &[&str]) -> Result<Vec<Route>, Failed> {
        let route = |word: &&str| {
            let name = word.trim_end_matches(':');
            Ok(Route { to: self.voice(name)?, filter: name != *word })
        };
        words.iter().map(route).collect()
    }

    /// Runs one command. `inside`: from a callback.
    fn command(&self, engine: &mut Engine, text: &str, inside: bool) -> Result<(), Failed> {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let mut op = 0;
        if let Some(set) = words.last().and_then(|word| word.strip_prefix("op=")) {
            op = flags(set);
            words.pop();
        }
        let floats = |from: usize| words[from..].iter().map(|word| number(word)).collect::<Vec<f32>>();
        // What the DLL refuses on the engine's thread.
        if inside && matches!(words[0], "submix" | "source" | "routes" | "chain") {
            return Err(Failed::Refused);
        }
        match words[0] {
            "submix" | "source" => {
                let source = words[0] == "source";
                let rest = &words[if source { 7 } else { 6 }..];
                let split = rest.iter().position(|word| *word == ">");
                let routes = split.map(|at| self.routes(&rest[at + 1..])).transpose()?;
                let channels: u32 = number(words[if source { 3 } else { 2 }]);
                let (effects, on) = self.effects(&rest[..split.unwrap_or(rest.len())], channels);
                let (voice, kind) = if source {
                    let (sample, mask) = words[2].split_once('/').unwrap_or((words[2], "0"));
                    let sample = match sample {
                        "u8" | "s8" => Sample::U8,
                        "s16" => Sample::I16,
                        "s24" => Sample::I24,
                        "s32" => Sample::I32,
                        "f32" => Sample::F32,
                        _ => return Err(Failed::Refused),
                    };
                    let mask = u32::from_str_radix(mask, 16).unwrap();
                    let format = Format { channels, rate: number(words[4]), sample, mask };
                    let voice = engine.source(&format, flags(words[5]), number(words[6]), routes.as_deref(), effects)?;
                    (voice, Some((channels, sample)))
                } else {
                    let voice = engine.submix(channels, number(words[3]), number(words[4]), flags(words[5]), routes.as_deref(), effects)?;
                    (voice, None)
                };
                for (index, on) in on.into_iter().enumerate().filter(|(_, on)| !on) {
                    engine.set(voice, Set::Effect { index: index as u32, on }, 0)?;
                }
                self.names.borrow_mut().push(Named { name: words[1].into(), voice, source: kind, channels });
                return Ok(());
            }
            "commit" => {
                if flags(words[1]) == u32::MAX {
                    return Err(Failed::Refused);
                }
                engine.commit(flags(words[1]));
                return Ok(());
            }
            "note" => {
                self.log.line(&format!("# {}", words[1]));
                return Ok(());
            }
            _ => {}
        }
        let voice = self.voice(words[1])?;
        let to = |word: &str| if word == "-" { Ok(None) } else { self.voice(word).map(Some) };
        let filter = |from: usize| Filter { kind: number(words[from]), frequency: number(words[from + 1]), one_over_q: number(words[from + 2]) };
        let gains;
        let bytes;
        let what = match words[0] {
            "routes" => {
                let routes = if words.get(2) == Some(&"default") { self.routes(&["master"])? } else { self.routes(&words[2..])? };
                engine.set(voice, Set::Outputs(&routes), 0)?;
                return Ok(());
            }
            "chain" => {
                let channels = self.names.borrow().iter().rev().find(|n| n.voice == voice).unwrap().channels;
                let (mut effects, on) = self.effects(&words[2..], channels);
                // 2.9 allows no other number of channels at the end, but finds
                // that out late; the DLL knows the version.
                let out = effects.last().map_or(channels, |effect| effect.channels().1);
                if Some(out) != engine.out_channels(voice) {
                    let to = engine.outputs_of(voice).next().filter(|_| engine.state(voice).is_some());
                    let rate = engine.details(to.unwrap_or(voice)).unwrap().1;
                    effects.iter_mut().for_each(|effect| effect.lock(rate, rate / 100));
                    return Err(Failed::Refused);
                }
                engine.effects(voice, effects)?;
                for (index, on) in on.into_iter().enumerate().filter(|(_, on)| !on) {
                    engine.set(voice, Set::Effect { index: index as u32, on }, 0)?;
                }
                return Ok(());
            }
            "getmatrix" => {
                let mut gains = vec![-1.0; number::<usize>(words[3]) * number::<usize>(words[4])];
                engine.matrix(voice, Some(self.voice(words[2])?), &mut gains);
                self.log.line(&format!("m {} {}{}", words[1], words[2], hex(&gains)));
                return Ok(());
            }
            "getfilter" => {
                let filter = match words.get(2) {
                    Some(to) => engine.output_filter(voice, Some(self.voice(to)?)),
                    None => engine.filter(voice),
                };
                let filter = filter.unwrap();
                let shown = hex(&[filter.kind as f32, filter.frequency, filter.one_over_q]);
                self.log.line(&format!("f {} {}{shown}", words[1], words.get(2).unwrap_or(&"-")));
                return Ok(());
            }
            "destroy" => {
                self.names.borrow_mut().retain(|n| n.voice != voice);
                // Windows says nothing if the voice has to stay.
                let _ = engine.destroy(voice);
                return Ok(());
            }
            "state" => {
                let (context, queued, played) = engine.state(voice).unwrap();
                self.log.line(&format!("s {} {} {context} {queued} {played}", self.log.pass.get(), words[1]));
                return Ok(());
            }
            "submit" => return self.submit(engine, voice, &words),
            "flush" => return Ok(engine.flush(voice, &mut |engine, event| self.happened(engine, event))?),
            "eos" => return Ok(engine.end_of_stream(voice)?),
            "rate" => return Ok(engine.source_rate(voice, number(words[2]), false)?),
            "matrix" => {
                gains = floats(5);
                Set::Matrix { to: to(words[2])?, from: number(words[3]), into: number(words[4]), gains: &gains }
            }
            "volume" => Set::Volume(number(words[2])),
            "channels" => {
                gains = floats(2);
                Set::Channels(&gains)
            }
            "filter" => Set::Filter(filter(2)),
            "sendfilter" => {
                let to = to(words[2])?.or_else(|| engine.outputs_of(voice).next()).ok_or(Failed::Refused)?;
                Set::OutputFilter(to, filter(3))
            }
            "effect" => Set::Effect { index: number(words[2]), on: words[3] == "on" },
            "param" => {
                bytes = number::<f32>(words[3]).to_le_bytes();
                Set::Parameters { index: number(words[2]), bytes: &bytes }
            }
            "ratio" => Set::Ratio(number(words[2])),
            "start" => Set::Start,
            "stop" => Set::Stop { tails: words.get(2) == Some(&"tails") },
            "exitloop" => Set::ExitLoop,
            word => panic!("no command {word}"),
        };
        Ok(engine.set(voice, what, op)?)
    }

    fn submit(&self, engine: &mut Engine, voice: Voice, words: &[&str]) -> Result<(), Failed> {
        let (channels, sample) = self.names.borrow().iter().rev().find(|n| n.voice == voice).and_then(|n| n.source).unwrap();
        let bytes = generate(words[3], sample, number::<u32>(words[4]) * channels);
        let mut buffer = Buffer {
            flags: 0,
            bytes: bytes.as_ptr(),
            len: bytes.len() as u32,
            play: (0, 0),
            looped: (0, 0),
            loops: 0,
            context: number(words[2]),
        };
        for word in &words[5..] {
            let numbers = |list: &str| list.split(',').map(number::<u32>).collect::<Vec<u32>>();
            if *word == "eos" {
                buffer.flags = opos_xaudio::END_OF_STREAM;
            } else if let Some(list) = word.strip_prefix("play=") {
                let list = numbers(list);
                buffer.play = (list[0], list.get(1).copied().unwrap_or(0));
            } else if let Some(list) = word.strip_prefix("loop=") {
                let list = numbers(list);
                buffer.looped = (list[0], list.get(1).copied().unwrap_or(0));
                buffer.loops = list.get(2).copied().unwrap_or(0);
            } else if let Some(len) = word.strip_prefix("bytes=") {
                buffer.len = flags(len);
            }
        }
        // 2.9 refuses an empty buffer; the DLL knows the version.
        if buffer.len == 0 {
            return Err(Failed::Refused);
        }
        // The heap block stays where it is when the vector moves.
        self.memory.borrow_mut().push(bytes);
        Ok(engine.submit(voice, buffer)?)
    }

    fn perform(&self, engine: &mut Engine, line: &Line, inside: bool) {
        match self.command(engine, &line.text, inside) {
            Ok(()) => {}
            Err(Failed::Refused) => self.log.line(&format!("r {} {REFUSED}", line.number)),
            Err(Failed::NoVoice) => self.log.line(&format!("r {} no voice", line.number)),
        }
    }

    fn at(&self, engine: &mut Engine, when: When, inside: bool) {
        self.lines.iter().filter(|line| line.when == when).for_each(|line| self.perform(engine, line, inside));
    }

    fn happened(&self, engine: &mut Engine, event: Event) {
        let pass = self.log.pass.get();
        let (what, voice, value) = match event {
            Event::PassStart => {
                self.log.line(&format!("e {pass} pass+"));
                return self.at(engine, When::InPass(pass), true);
            }
            Event::PassEnd => return self.log.line(&format!("e {pass} pass-")),
            Event::VoicePassStart(voice, bytes) => ("voice+", voice, bytes as usize),
            Event::VoicePassEnd(voice) => ("voice-", voice, 0),
            Event::BufferStart(voice, context) => ("buffer+", voice, context),
            Event::BufferEnd(voice, context) => ("buffer-", voice, context),
            Event::LoopEnd(voice, context) => ("loop", voice, context),
            Event::StreamEnd(voice) => ("stream-", voice, 0),
            Event::Effects(aside) => return aside.run(),
            Event::Parameters(told) => return told.run(),
        };
        let name = self.names.borrow().iter().find(|n| n.voice == voice).unwrap().name.clone();
        self.log.line(&format!("e {pass} {what} {name} {value}"));
        for line in &self.lines {
            if let When::On(event, on, count) = &line.when && event == what && *on == name {
                count.set(count.get().wrapping_sub(1));
                if count.get() == 0 {
                    self.perform(engine, line, true);
                }
            }
        }
    }
}

/// Plays `scene`, which begins with its "scene" line, and returns its log.
pub fn play(scene: &str) -> String {
    let mut player = Player { log: Log::default(), lines: Vec::new(), names: RefCell::default(), memory: RefCell::default() };
    let (mut passes, mut master) = (10, "2 48000");
    for (i, line) in scene.lines().enumerate() {
        let line = line.split('#').next().unwrap().trim();
        let mut push = |when, text: &str| player.lines.push(Line { number: i + 1, when, text: text.trim().into() });
        let numbered = |line: &'_ str| -> (i32, String) {
            let (pass, text) = line[1..].split_once(' ').unwrap();
            (number(pass), text.into())
        };
        if line.is_empty() || line.starts_with("scene ") {
        } else if let Some(count) = line.strip_prefix("passes ") {
            passes = number(count);
        } else if let Some(words) = line.strip_prefix("master ") {
            master = words;
        } else if line.starts_with('@') {
            let (pass, text) = numbered(line);
            push(When::InPass(pass), &text);
        } else if line.starts_with('!') {
            let (pass, text) = numbered(line);
            push(When::AfterPass(pass), &text);
        } else if let Some(rest) = line.strip_prefix("on ") {
            let words: Vec<&str> = rest.splitn(4, ' ').collect();
            push(When::On(words[0].into(), words[1].into(), Cell::new(number(words[2]))), words[3]);
        } else {
            push(When::Before, line);
        }
    }

    let mut engine = Engine::new();
    player.log.pass.set(-1);
    let words: Vec<&str> = master.split_whitespace().collect();
    let channels = number(words[0]);
    let (effects, _) = player.effects(&words[2..], channels);
    let voice = engine.master(channels, number(words[1]), effects).ok().unwrap();
    engine.set(voice, Set::Volume(1.0 / 1_048_576.0), 0).ok().unwrap();
    player.names.borrow_mut().push(Named { name: "master".into(), voice, source: None, channels });

    player.at(&mut engine, When::Before, false);
    let mut out = vec![0.0; channels as usize * (engine.details(voice).unwrap().1 / 100) as usize];
    for pass in 0..passes {
        engine.start();
        player.log.pass.set(pass);
        engine.run(&mut out, &mut |engine, event| player.happened(engine, event));
        // Windows's engine was stopped only where something was to be done.
        if pass + 1 == passes || player.lines.iter().any(|line| line.when == When::AfterPass(pass)) {
            engine.stop(&mut |engine, event| player.happened(engine, event));
            player.at(&mut engine, When::AfterPass(pass), false);
        }
    }
    player.log.text.take()
}
