//! Self-tests of the HD Audio driver (Phase 7, piece 4). They drive each
//! [`Card`] itself: no mixer runs, and nothing else has a card open.
//!
//! The sound step's machine (`opos.sound`) has one of the two controllers
//! QEMU knows, with a WAV file instead of a speaker, and
//! `opos.sound_rates=48000` says at what rate that file is written (one
//! rate for each card, if there are several). A test plays samples that are
//! computed from a seed ([`noise`]) and says so with a line
//!
//! `OPOS-SOUND card=<n> rate=<Hz> kind=<exact|stops|gap|loop> seed=<n> frames=<n> period=<n> ring=<n> stops=<n,n>`
//!
//! (`stops`: the positions it was stopped at.)
//!
//! The harness (`xtask/src/sound/`) computes the same samples and looks for
//! them in the file after the machine has ended: this side cannot know what
//! was heard, only that it was in time. Several cards play at once, a thread
//! for each.
//!
//! * `hda_outputs`: what the outputs say, every rate and size they offer
//!   opened and run (silently), the amplifier's range, and every argument
//!   `open` must refuse.
//! * `hda_samples_exact`: a second and a half of samples through a ring that is
//!   filled while it plays, its pages scattered in memory.
//! * `hda_start_stop_start`: the same, stopped twice for a while.
//! * `hda_immediate`: a controller whose command rings cannot be used: they
//!   stand still, and samples come out through the immediate registers' verbs.
//! * `hda_ring_wraps`: a ring of 20 ms goes round 1,000 times.
//! * `hda_positions`: two threads ask for the position as fast as they can.
//! * `hda_silence`: samples, a long nothing, samples; and a ring that was
//!   never written.
//! * `hda_interrupts`: one for each period and how late they come
//!   (OPOS-METRIC `hda`), none once the card has stopped.
//! * `hda_jack_report`: a jack's report that a verb finds in the ring before
//!   the interrupt does wakes who waits for it.

use super::objects::eventually;
use super::{TestResult, Tests};
use crate::arch::cpu::rdtsc;
use crate::audio::Card;
use crate::drivers::hda::{self, Hda};
use crate::mm::{PAGE_SIZE, phys_to_virt, pmm};
use crate::sync::SpinLock;
use crate::{fwcfg, ntstatus, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::audio as abi;

pub const TESTS: Tests = &[
    ("hda_outputs", hda_outputs),
    ("hda_samples_exact", hda_samples_exact),
    ("hda_start_stop_start", hda_start_stop_start),
    ("hda_silence", hda_silence),
    ("hda_immediate", hda_immediate),
    ("hda_ring_wraps", hda_ring_wraps),
    ("hda_positions", hda_positions),
    ("hda_interrupts", hda_interrupts),
    ("hda_jack_report", hda_jack_report),
];

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

/// The noise of the exact tests (ARCHITECTURE.md, `measure::noise`), left and
/// right in turn, as `xtask/src/sound/record.rs` computes it.
fn noise(seed: u64, frames: u64) -> Vec<[i16; 2]> {
    let mut x = seed;
    let mut next = || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16
    };
    (0..frames).map(|_| [next(), next()]).collect()
}

/// The cards and the rate each one's file is written at; none (and a word
/// about it) on a machine without.
fn cards() -> Result<Vec<(Arc<Hda>, u32)>, String> {
    let cards = hda::cards();
    let rates = fwcfg::value("opos.sound_rates").unwrap_or_default();
    let rates: Vec<u32> = rates.split(',').filter(|r| !r.is_empty()).filter_map(|r| r.parse().ok()).collect();
    if cards.is_empty() && !fwcfg::has_flag("opos.sound") {
        kprintln!("  (no sound card: nothing to test)");
        return Ok(Vec::new());
    }
    check!(!cards.is_empty(), "the harness gave a sound card and there is none");
    check!(rates.is_empty() || rates.len() == cards.len(), "{} card(s), the harness gave {}", cards.len(), rates.len());
    Ok(cards.into_iter().enumerate().map(|(i, c)| (c, rates.get(i).copied().unwrap_or(48_000))).collect())
}

/// Runs `f(index, card, rate)` for every card at the same time.
fn on_every_card(f: fn(usize, &Arc<Hda>, u32) -> TestResult) -> TestResult {
    let failed: Arc<SpinLock<Vec<String>>> = Arc::new(SpinLock::new(Vec::new()));
    let mut threads = Vec::new();
    for (i, (card, rate)) in cards()?.into_iter().enumerate() {
        let failed = failed.clone();
        threads.push(sched::spawn("hda test", move || {
            if let Err(e) = f(i, &card, rate) {
                failed.lock().push(format!("card {i}: {e}"));
            }
            card.close();
        }));
    }
    for t in &threads {
        t.join();
    }
    let failed = failed.lock();
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
}

/// A cyclic buffer of single pages, in no order in memory, freed with it.
struct Ring {
    pages: Vec<u64>,
    frames: u64,
}

impl Ring {
    fn new(card: &Hda, frames: u64) -> Result<Ring, String> {
        let limit = if card.low_memory() { 1 << 32 } else { u64::MAX };
        let mut ring = Ring { pages: Vec::new(), frames };
        for i in 0..(frames * 4).div_ceil(PAGE_SIZE) {
            let page = pmm::alloc_contiguous_below(1, 1, limit).ok_or("no memory for the ring")?;
            // SAFETY: a page just allocated, in the direct map.
            unsafe { core::ptr::write_bytes(phys_to_virt(page) as *mut u8, 0, PAGE_SIZE as usize) };
            // Every other page goes to the front: neighbours are apart.
            ring.pages.insert(if i % 2 == 0 { 0 } else { ring.pages.len() }, page);
        }
        Ok(ring)
    }

    fn put(&self, frame: u64, sample: [i16; 2]) {
        let at = frame % self.frames * 4;
        let page = phys_to_virt(self.pages[(at / PAGE_SIZE) as usize]);
        // SAFETY: inside a page of the ring, aligned; the device only reads.
        unsafe { ((page + at % PAGE_SIZE) as *mut [i16; 2]).write_volatile(sample) };
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        for &p in &self.pages {
            pmm::free_frame(p);
        }
    }
}

fn how(rate: u32, period: u32, periods: u32) -> abi::OpenOutput {
    abi::OpenOutput { output: 0, rate, bits: abi::BITS_16, period, periods, reserved: 0 }
}

fn open(card: &Hda, ring: &Ring, how: &abi::OpenOutput) -> TestResult {
    card.open(how, &ring.pages).map_err(|e| format!("open {} Hz, {}x{}: {e:#x}", how.rate, how.periods, how.period))
}

fn start(card: &Hda) -> TestResult {
    card.start().map_err(|e| format!("start: {e:#x}"))
}

/// Time by the card's link, which its streams run on. The TSC will not do:
/// a busy host lets it be calibrated wrongly by a factor of 1.5 and more.
struct Stopwatch<'a>(&'a Hda, u32);

impl Stopwatch<'_> {
    fn start(card: &Hda) -> Stopwatch<'_> {
        Stopwatch(card, card.link_clock())
    }

    /// Microseconds; right for 178 seconds.
    fn us(&self) -> u64 {
        u64::from(self.0.link_clock().wrapping_sub(self.1)) / 24
    }
}

/// Frames the test plays after its samples, so that the last ones are out
/// of every buffer behind the ring when the card stops.
const TAIL: u64 = 4_800;

/// Plays the frames `sound` and then [`TAIL`] of silence through a
/// ring of 16 periods of 10 ms, filled as it empties. The card is stopped
/// for 60 ms at each position of `stops`. Err("late...") if the filling
/// came too late, which a busy host can cause. Returns the positions at
/// which it stood still.
fn play(card: &Hda, rate: u32, sound: &[[i16; 2]], stops: &[u64]) -> Result<Vec<u64>, String> {
    let frames = sound.len() as u64;
    // 10 ms, in whole blocks of 128 bytes.
    let period = (rate / 100).next_multiple_of(32);
    let ring = Ring::new(card, u64::from(period) * 16)?;
    open(card, &ring, &how(rate, period, 16))?;
    let mut filled = 0;
    let mut fill = |to: u64| {
        while filled < to {
            ring.put(filled, sound.get(filled as usize).copied().unwrap_or_default());
            filled += 1;
        }
    };
    fill(ring.frames);
    let mut ready = ring.frames;
    start(card)?;
    let deadline = rdtsc() + time::us_to_ticks((frames + TAIL) * 1_000_000 / u64::from(rate) + 10_000_000);
    let (mut last, mut stops, mut stopped) = (0, stops.iter(), Vec::new());
    let mut stop = stops.next();
    let result = loop {
        let at = card.position().0;
        check!(at >= last, "the position went back from {last} to {at}");
        // Checked before filling: what was not there in time was not heard.
        check!(at <= ready, "late: at {at}, filled to {ready}");
        last = at;
        if at >= frames + TAIL {
            break Ok(stopped);
        }
        // The period being played is left alone.
        ready = ready.max(at + ring.frames - u64::from(period));
        fill(ready);
        if stop.is_some_and(|&s| at >= s) {
            card.stop();
            let still = card.position().0;
            sched::sleep_ms(60);
            let later = card.position().0;
            check!(still == later, "stopped, and the position moved from {still} to {later}");
            check!(still >= at, "stopping took the position back from {at} to {still}");
            last = still;
            stopped.push(still);
            stop = stops.next();
            start(card)?;
        }
        if rdtsc() > deadline {
            break Err(format!("only {at} of {} frames in the time given", frames + TAIL));
        }
        sched::sleep_ms(2);
    };
    card.close();
    result
}

/// `play`, again with another seed when the host made it late (three times
/// at most), with nothing in the frames `silent`.
fn play_noise(i: usize, card: &Hda, rate: u32, kind: &str, frames: u64, stops: &[u64], silent: Range<usize>) -> TestResult {
    let mut result = Ok(Vec::new());
    for _ in 0..3 {
        let seed = rdtsc();
        let mut sound = noise(seed, frames);
        sound[silent.clone()].fill([0; 2]);
        result = play(card, rate, &sound, stops);
        let period = (rate / 100).next_multiple_of(32);
        match &result {
            Err(e) if e.starts_with("late") => {
                kprintln!("  card {i}: {e}; again");
                card.close();
            }
            Err(_) => break,
            Ok(stopped) => {
                let stopped: Vec<String> = stopped.iter().map(|s| format!("{s}")).collect();
                kprintln!("OPOS-SOUND card={i} rate={rate} kind={kind} seed={seed} frames={frames} period={period} ring={} stops={}", period * 16, stopped.join(","));
                return Ok(());
            }
        }
    }
    result.map(|_| ())
}

/// [`play_noise`] twice: a host that stands still damages what QEMU records
/// without a sign in here, and one of the two must have come through whole.
fn play_twice(i: usize, card: &Hda, rate: u32, kind: &str, frames: u64, stops: &[u64], silent: Range<usize>) -> TestResult {
    play_noise(i, card, rate, kind, frames, stops, silent.clone())?;
    play_noise(i, card, rate, kind, frames, stops, silent)
}

fn hda_outputs() -> TestResult {
    let free = pmm::stats().free;
    let cards = cards()?;
    for (i, (card, _)) in cards.iter().enumerate() {
        let outputs = card.outputs();
        check!(!outputs.is_empty(), "card {i} has no output");
        check!(outputs.len() <= abi::MAX_OUTPUTS, "card {i} has {} outputs", outputs.len());
        for (n, o) in outputs.iter().enumerate() {
            let name: String = o.name.iter().take_while(|&&c| c != 0).map(|&c| c as u8 as char).collect();
            kprintln!("  card {i} output {n}: {name}, rates {:#x}, sizes {:#x}, {} to {} hundredths of a dB", o.rates, o.bits, o.quietest, o.loudest);
            check!(o.id == n as u32 && o.reserved == 0, "output {n} has id {} and reserved {}", o.id, o.reserved);
            check!((abi::KIND_SPEAKER..=abi::KIND_DIGITAL).contains(&o.kind), "output {n} is of kind {}", o.kind);
            check!(!name.is_empty() && o.rates != 0 && o.bits != 0, "output {n} plays nothing");
            check!(o.quietest <= 0 && o.loudest >= 0, "output {n}'s amplifier has no 0 dB");
            // The abi's 48 kHz, 16 bits: what the mixer needs at least.
            check!(o.rates & 1 << 2 != 0 && o.bits & abi::BITS_16 != 0, "output {n} has no 48 kHz at 16 bits");
        }
        let result = every_format(card, &outputs[0]).and_then(|()| refusals(card));
        card.close();
        result.map_err(|e| format!("card {i}: {e}"))?;
    }
    let now = pmm::stats().free;
    check!(cards.is_empty() || now + (64 << 12) >= free, "{} KiB of memory gone", (free - now) >> 10);
    Ok(())
}

/// Opens everything the output offers and lets it run for a moment.
fn every_format(card: &Hda, output: &abi::Output) -> TestResult {
    let ring = Ring::new(card, 16 * 1024)?;
    for (r, &rate) in abi::RATES.iter().enumerate().filter(|(r, _)| output.rates & 1 << r != 0) {
        for bits in [abi::BITS_16, abi::BITS_24, abi::BITS_32].into_iter().filter(|b| output.bits & b != 0) {
            // 8-byte frames at most: 8 periods of 1,024 frames fit.
            let how = abi::OpenOutput { bits, ..how(rate, 1024, 8) };
            match card.open(&how, &ring.pages) {
                Ok(()) => {}
                // A size not offered at this rate.
                Err(ntstatus::INVALID_PARAMETER) if output.bits.count_ones() > 1 => continue,
                Err(e) => return Err(format!("{rate} Hz (rate {r}), size {bits}: {e:#x}")),
            }
            check!(card.position().0 == 0, "a stream just opened is at {}", card.position().0);
            runs_at(card, rate)?;
            card.close();
        }
    }
    open(card, &ring, &how(48_000, 480, 4))?;
    check!(card.amplifier(0) == 0, "the amplifier cannot give 0 dB");
    check!(card.amplifier(i32::MIN) == output.quietest, "the quietest is not {}", output.quietest);
    check!(card.amplifier(i32::MAX) == output.loudest, "the loudest is not {}", output.loudest);
    let mut last = output.quietest;
    for value in (output.quietest..=output.loudest).step_by(50) {
        let got = card.amplifier(value);
        check!(got >= last && got.abs_diff(value) <= 600, "asked for {value}, got {got} after {last}");
        last = got;
    }
    check!(card.amplifier(0) == 0, "the amplifier does not go back to 0 dB");
    card.close();
    Ok(())
}

/// Runs what is open for a moment, up to three times: a host that stands
/// still puts QEMU's card behind, and nothing puts it ahead.
fn runs_at(card: &Hda, rate: u32) -> TestResult {
    let mut result = Ok(());
    for _ in 0..3 {
        let from = card.position().0;
        start(card)?;
        let watch = Stopwatch::start(card);
        sched::sleep_ms(120);
        card.stop();
        let (played, us) = (card.position().0 - from, watch.us());
        let due = us * u64::from(rate) / 1_000_000;
        // Devices fetch ahead and move in lumps: this tells one rate from
        // its neighbour at a glance, no more.
        check!(played < due * 2, "{rate} Hz: {played} frames in {us} us, {due} expected");
        if played * 2 > due {
            return Ok(());
        }
        result = Err(format!("{rate} Hz: only {played} frames in {us} us, {due} expected"));
    }
    result
}

/// What `open` and the calls around it must refuse, or bear.
fn refusals(card: &Hda) -> TestResult {
    let ring = Ring::new(card, 4096)?;
    card.stop();
    card.close();
    check!(card.start() == Err(ntstatus::INVALID_DEVICE_STATE), "start without open");
    let good = how(48_000, 480, 4);
    let bad = [
        ("a rate nobody has", abi::OpenOutput { rate: 12_345, ..good }),
        ("rate 0", abi::OpenOutput { rate: 0, ..good }),
        ("size 0", abi::OpenOutput { bits: 0, ..good }),
        ("two sizes at once", abi::OpenOutput { bits: abi::BITS_16 | abi::BITS_32, ..good }),
        ("an output that is not there", abi::OpenOutput { output: 200, ..good }),
        ("one period", abi::OpenOutput { periods: 1, ..good }),
        ("17 periods", abi::OpenOutput { periods: 17, ..good }),
        ("an empty period", abi::OpenOutput { period: 0, ..good }),
        ("a period of 1,924 bytes", abi::OpenOutput { period: 481, ..good }),
        ("more than there is memory for", abi::OpenOutput { period: 4096, ..good }),
        ("a length beyond 32 bits", abi::OpenOutput { period: 0xFFFF_FFE0, periods: 16, ..good }),
    ];
    for (what, how) in bad {
        let got = card.open(&how, &ring.pages);
        check!(got == Err(ntstatus::INVALID_PARAMETER), "{what}: {got:?}");
    }
    open(card, &ring, &good)?;
    check!(card.open(&good, &ring.pages) == Err(ntstatus::INVALID_DEVICE_STATE), "opened twice");
    start(card)?;
    start(card)?;
    card.stop();
    card.stop();
    card.close();
    card.close();
    Ok(())
}

fn hda_samples_exact() -> TestResult {
    on_every_card(|i, card, rate| play_twice(i, card, rate, "exact", u64::from(rate) * 3 / 2, &[], 0..0))
}

fn hda_start_stop_start() -> TestResult {
    on_every_card(|i, card, rate| {
        let second = u64::from(rate);
        play_twice(i, card, rate, "stops", second, &[second / 5, second * 3 / 5], 0..0)
    })
}

fn hda_silence() -> TestResult {
    on_every_card(|i, card, rate| {
        // Nothing for longer than the ring: old samples would come round.
        play_twice(i, card, rate, "gap", 24_000, &[], 4_800..19_200)?;
        // A ring nobody ever wrote to.
        play(card, rate, &[], &[]).map(|_| ())
    })
}

fn hda_immediate() -> TestResult {
    on_every_card(|i, card, rate| {
        let vendors = card.vendors();
        check!(card.uses_rings() && card.rings_run(), "the command rings do not work");
        check!(vendors.iter().all(|v| v.is_some_and(|v| v != 0)), "asked through the rings, the codecs are {vendors:x?}");
        card.restart_rings(true);
        let result = without_rings(i, card, rate, &vendors);
        card.close();
        // The tests after this one use the rings again.
        card.restart_rings(false);
        result?;
        check!(card.uses_rings() && card.rings_run(), "the command rings do not start again");
        let again = card.vendors();
        check!(again == vendors, "asked through the rings again, the codecs are {again:x?}, not {vendors:x?}");
        Ok(())
    })
}

/// The part of [`hda_immediate`] in which the rings are off.
fn without_rings(i: usize, card: &Hda, rate: u32, vendors: &[Option<u32>]) -> TestResult {
    check!(!card.uses_rings(), "rings of 256 and of 16 entries are used together");
    check!(!card.rings_run(), "the rings run beside the immediate registers");
    let direct = card.vendors();
    check!(direct == vendors, "asked through the immediate registers, the codecs are {direct:x?}, not {vendors:x?}");
    play_twice(i, card, rate, "exact", u64::from(rate) / 2, &[], 0..0)
}

/// How often `hda_ring_wraps` goes round.
const ROUNDS: u64 = 1_000;

fn hda_ring_wraps() -> TestResult {
    on_every_card(|i, card, rate| {
        // Two periods, the fewest, written once: the filling cannot be late.
        // Not shorter than 10 ms, as QEMU fetches nothing between a period's
        // end and its interrupt's handling: a busy host makes gaps of that.
        let period = (rate / 100).next_multiple_of(32);
        let ring = Ring::new(card, u64::from(period) * 2)?;
        let seed = rdtsc();
        for (f, sample) in noise(seed, ring.frames).into_iter().enumerate() {
            ring.put(f as u64, sample);
        }
        open(card, &ring, &how(rate, period, 2))?;
        let before = card.counters.periods.load(Ordering::Relaxed);
        start(card)?;
        let frames = ROUNDS * ring.frames;
        let deadline = rdtsc() + time::us_to_ticks(frames * 1_000_000 / u64::from(rate) * 2 + 10_000_000);
        let mut last = 0;
        while last < frames + TAIL {
            let at = card.position().0;
            check!(at >= last, "the position went back from {last} to {at}");
            check!(rdtsc() < deadline, "only {at} of {frames} frames in the time given");
            last = at;
            sched::sleep_ms(1);
        }
        card.stop();
        let end = card.position().0;
        let periods = card.counters.periods.load(Ordering::Relaxed) - before;
        card.close();
        check!(periods.abs_diff(end / u64::from(period)) <= 1, "{periods} periods reported, the position says {}", end / u64::from(period));
        kprintln!("OPOS-SOUND card={i} rate={rate} kind=loop seed={seed} frames={frames} period={period} ring={} stops=", ring.frames);
        Ok(())
    })
}

fn hda_positions() -> TestResult {
    on_every_card(|i, card, rate| {
        let mut result = Ok(());
        for _ in 0..3 {
            result = watch_positions(i, card, rate);
            match &result {
                // QEMU's card waits for its interrupts: a host that stands
                // still puts it behind. Nothing puts it ahead.
                Err(e) if e.starts_with("behind") => kprintln!("  card {i}: {e}; again"),
                _ => break,
            }
            card.close();
        }
        result
    })
}

/// Two threads ask for two seconds. Err("behind...") if the card fell behind
/// its own clock.
fn watch_positions(i: usize, card: &Arc<Hda>, rate: u32) -> TestResult {
    let ring = Ring::new(card, 1920)?;
    open(card, &ring, &how(rate, 480, 4))?;
    check!(card.position().0 == 0, "a stream just opened is at {}", card.position().0);
    // The highest position either thread was given.
    let highest = Arc::new(AtomicU64::new(0));
    let start_at = rdtsc();
    start(card)?;
    let link = Stopwatch::start(card);
    let watch = {
        let (card, highest) = (card.clone(), highest.clone());
        move || -> Result<(u64, u64), String> {
            let (mut asked, mut largest, mut last_time) = (0, 0, 0);
            while rdtsc() - start_at < time::us_to_ticks(2_000_000) {
                let floor = highest.load(Ordering::SeqCst);
                let (at, when) = card.position();
                let before = highest.fetch_max(at, Ordering::SeqCst);
                check!(at >= floor, "the position went back from {floor} to {at}");
                check!(when >= last_time, "the time went back from {last_time} to {when}");
                last_time = when;
                if at > before && before != 0 {
                    largest = largest.max(at - before);
                }
                asked += 1;
                // Now and then a pause, so that both see jumps.
                if asked % 1024 == 0 {
                    sched::sleep_us(asked % 7 * 300);
                }
            }
            Ok((asked, largest))
        }
    };
    let other: Arc<SpinLock<TestResult>> = Arc::new(SpinLock::new(Ok(())));
    let thread = {
        let (watch, other) = (watch.clone(), other.clone());
        sched::spawn("hda watch", move || {
            let r = watch().map(|_| ());
            *other.lock() = r;
        })
    };
    let mine = watch();
    thread.join();
    card.stop();
    let us = link.us();
    let (end, _) = card.position();
    let (asked, largest) = mine?;
    other.lock().clone()?;
    check!(end >= highest.load(Ordering::SeqCst), "stopped at {end}, before {}", highest.load(Ordering::SeqCst));
    let due = us * u64::from(rate) / 1_000_000;
    kprintln!("  card {i}: {asked} positions, largest step {largest} frames, {end} frames where the clock says {due}");
    // 100 ms either way, for what is fetched ahead.
    let slack = u64::from(rate) / 10;
    check!(end < due + slack, "{end} frames, the clock says {due}");
    check!(end + slack > due, "behind: {end} frames, the clock says {due}");
    Ok(())
}

fn hda_jack_report() -> TestResult {
    for (i, (card, _)) in cards()?.into_iter().enumerate() {
        check!(card.uses_rings(), "card {i}: its command rings do not work");
        // Long enough never to end by itself before it is looked at.
        let waiter = {
            let card = card.clone();
            sched::spawn("hda report", move || card.await_report(Some(10_000)))
        };
        check!(eventually(5_000, || waiter.state() == sched::State::Blocked), "card {i}: the thread does not wait for a report");
        // No interrupt comes for this one, so the next verb must find it, and
        // has woken the thread when it returns.
        card.pretend_report();
        let vendors = card.vendors();
        check!(waiter.state() != sched::State::Blocked, "card {i}: a report was taken out of the ring and nobody was woken");
        check!(vendors.iter().all(|v| v.is_some_and(|v| v != 0)), "card {i}: the verb beside the report got {vendors:x?}");
        waiter.join();
    }
    Ok(())
}

fn hda_interrupts() -> TestResult {
    on_every_card(|i, card, rate| {
        let ring = Ring::new(card, 1920)?;
        open(card, &ring, &how(rate, 480, 4))?;
        const PERIODS: usize = 300;
        card.record_periods(PERIODS);
        let (interrupts, periods) = (card.counters.interrupts.load(Ordering::Relaxed), card.counters.periods.load(Ordering::Relaxed));
        start(card)?;
        let link = Stopwatch::start(card);
        sched::sleep_ms(3_000);
        card.stop();
        let us = link.us();
        let interrupts = card.counters.interrupts.load(Ordering::Relaxed) - interrupts;
        let periods = card.counters.periods.load(Ordering::Relaxed) - periods;
        let end = card.position().0;
        check!(periods.abs_diff(end / 480) <= 1, "{periods} periods reported, the position says {}", end / 480);
        check!(interrupts <= periods + 8, "{interrupts} interrupts for {periods} periods");
        let times = card.record_periods(0);
        check!(times.len() > 100, "only {} periods in 3 s", times.len());
        // How much later than a period after the one before.
        let period = 480 * 10_000_000 / u64::from(rate);
        let late: Vec<u64> = times.windows(2).map(|t| (t[1] - t[0]).saturating_sub(period) / 10).collect();
        let (sum, most) = (late.iter().sum::<u64>(), late.iter().max().copied().unwrap_or(0));
        kprintln!(
            "OPOS-METRIC hda card={i} rate={rate} interrupts_per_s={} late_avg_us={} late_max_us={most}",
            interrupts * 1_000_000 / us.max(1),
            sum / late.len() as u64
        );
        // Stopped: silence costs nothing.
        let before = card.counters.interrupts.load(Ordering::Relaxed);
        sched::sleep_ms(100);
        let after = card.counters.interrupts.load(Ordering::Relaxed);
        check!(before == after, "{} interrupts from a card that stopped", after - before);
        let errors = card.counters.fifo_errors.load(Ordering::Relaxed) + card.counters.descriptor_errors.load(Ordering::Relaxed);
        check!(errors == 0, "{errors} FIFO or descriptor errors");
        Ok(())
    })
}
