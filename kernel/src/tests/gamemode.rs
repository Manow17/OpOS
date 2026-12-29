//! Self-tests for Game Mode (Phase 9): who the scheduler holds back while a
//! game runs, that nobody starves, and which program is a game.

use super::gpu::rig::Program;
use super::chain::rig::{Compositor, Presenter, Stage, Window};
use super::priority::{Crew, Rng, eventually, from_above, gets_to, ms, runs_at, soon};
use super::{TestResult, Tests, last_cpu};
use crate::arch::cpu;
use crate::gui::gamemode;
use crate::gui::queue::{self, Filter, Got};
use crate::gui::wm::{self, WM, WS_VISIBLE};
use crate::ntstatus::NtStatus;
use crate::percpu;
use crate::registry::{self, KeyObject};
use crate::sched::favour::{Favour, LOOK_US, Role};
use crate::sched::{self, Mutex, Standing, State, Thread};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use opos_winabi::user::HSHELL_OPOS_FULLSCREEN;

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub const TESTS: Tests = &[
    ("favour_sorts_threads", sorts_threads),
    ("favour_judges_by_need", judges_by_need),
    ("favour_lends_through_a_mutex", lends_through_a_mutex),
    ("favour_boosts_end", boosts_end),
    ("favour_boosts_are_lent", boosts_are_lent),
    ("favour_starves_nobody", starves_nobody),
    ("favour_gets_past_a_busy_processor", gets_past_a_busy_processor),
    ("favour_random_loads", random_loads),
    ("gamemode_which_program", which_program),
    ("gamemode_who_is_what", who_is_what),
    ("gamemode_other_pictures", other_pictures),
    ("gamemode_tells_a_new_shell", tells_a_new_shell),
];

/// The roles in these tests: by the thread's name.
fn by_name(t: &Thread) -> (Role, u64) {
    match t.name.as_str() {
        "served" => (Role::Served, 1),
        "opens" => (Role::Opening, 1),
        "sound" => (Role::Sounding, 2),
        "hog" | "back" => (Role::Background, 3),
        "light" => (Role::Background, 4),
        "crowd" => (Role::Background, 5),
        _ => (Role::Apart, 0),
    }
}

/// `n` looks as the gamemode thread has them; the longest time between two.
fn looks(favour: &mut Favour, n: usize, role: impl Fn(&Thread) -> (Role, u64)) -> u64 {
    let (mut longest, mut last) = (0, cpu::rdtsc());
    for _ in 0..n {
        favour.look(&role);
        sched::sleep_us(LOOK_US);
        let now = cpu::rdtsc();
        longest = longest.max(now - core::mem::replace(&mut last, now));
    }
    longest
}

/// Looks until `cond` holds, at most forty times.
fn looks_until(favour: &mut Favour, cond: impl Fn() -> bool) -> bool {
    (0..40).any(|_| {
        looks(favour, 1, by_name);
        cond()
    })
}

// --------------------------------------------------------- the scheduler --

/// Heavy threads go below the ordinary priorities, light ones stay, sound's
/// and the served go above; a heavy one that calms down is light again, and
/// afterwards all is as it was.
fn sorts_threads() -> TestResult {
    from_above(|| {
        let mut crew = Crew::new(60_000);
        let calm = Arc::new(AtomicUsize::new(0));
        let doze = |run: &super::priority::Run| {
            while run.going() {
                sched::sleep_ms(20);
            }
        };
        let hogs: Vec<_> = [(3, 1), (6, 2), (8, 3), (15, 3)].iter().map(|&(base, low)| (crew.hog(base, None), base, low)).collect();
        let turns = {
            let calm = calm.clone();
            crew.add("back", 9, None, move |run| {
                while run.going() && calm.load(SeqCst) == 0 {
                    core::hint::spin_loop();
                }
                doze(run);
            })
        };
        let light = crew.add("light", 8, None, doze);
        let sound = crew.add("sound", 10, None, doze);
        let served = crew.add("served", 8, None, doze);
        let opens = crew.add("opens", 8, None, |run| run.spin());
        let game = crew.add("game", 8, None, |run| run.spin());
        // Another program's sound, which uses far more than a light thread.
        let music = crew.add("back", 8, None, |run| {
            while run.going() {
                let end = cpu::rdtsc() + ms(3);
                while cpu::rdtsc() < end {
                    core::hint::spin_loop();
                }
                sched::sleep_ms(7);
            }
        });
        sched::set_multimedia(&music, Some(20));
        let mut favour = Favour::new();
        looks(&mut favour, 3, by_name);
        for (hog, base, low) in &hogs {
            // (One that had no processor yet has shown nothing.)
            check!(looks_until(&mut favour, || hog.standing() == Standing::Lowered), "a hog at {base} is {:?}", hog.standing());
            // (Or it waited too long and has a boost.)
            check!(eventually(2_000, || hog.priority() == *low), "a hog at {base} runs at {}, not at {low}", hog.priority());
            check!(hog.base_priority() == *base, "a hog's base changed from {base} to {}", hog.base_priority());
        }
        check!(looks_until(&mut favour, || turns.standing() == Standing::Lowered), "a busy thread is {:?}", turns.standing());
        check!(looks_until(&mut favour, || light.standing() == Standing::Light && light.priority() == 8), "a light thread is {:?} at {}", light.standing(), light.priority());
        check!(looks_until(&mut favour, || sound.standing() == Standing::Sounds && sound.priority() == 16), "a sound's thread is {:?} at {}", sound.standing(), sound.priority());
        runs_at(&served, 16, 0, "a served thread")?;
        runs_at(&opens, 15, 0, "a thread of a program that opens")?;
        check!(game.standing() == Standing::Own, "the game is {:?}", game.standing());
        runs_at(&game, 8, 0, "the game")?;
        for _ in 0..10 {
            looks(&mut favour, 1, by_name);
            // (Its share of a period may be used up: that is no part of this.)
            let spent = || sched::listed(&music) != 0;
            check!(music.standing() == Standing::Own && (spent() || music.priority() >= 8 || spent()), "a multimedia thread is {:?} at {}", music.standing(), music.priority());
        }
        // Calmed down it is light again, whatever runs over it.
        calm.store(1, SeqCst);
        check!(looks_until(&mut favour, || turns.standing() == Standing::Light), "a thread that calmed down is {:?}", turns.standing());
        // Many light threads of one process are a heavy load together.
        let crowd: Vec<_> = (0..12)
            .map(|_| {
                crew.add("crowd", 8, None, |run| {
                    while run.going() {
                        let end = cpu::rdtsc() + ms(3);
                        while cpu::rdtsc() < end {
                            core::hint::spin_loop();
                        }
                        sched::sleep_ms(80);
                    }
                })
            })
            .collect();
        let lowered = || crowd.iter().filter(|t| t.standing() == Standing::Lowered).count();
        check!(looks_until(&mut favour, || lowered() >= 6), "{} of a crowd of 12 are held back", lowered());
        sched::set_multimedia(&music, None);
        favour.end();
        for t in hogs.iter().map(|h| &h.0).chain([&turns, &light, &sound, &served, &opens, &game, &music]).chain(&crowd) {
            check!(t.standing() == Standing::Own, "{} is {:?} after the end", t.name, t.standing());
            runs_at(t, t.base_priority(), 2_000, "after the end")?;
        }
        crew.finish()
    })
}

/// Computes for that long.
fn work(us: u64) {
    let end = cpu::rdtsc() + ms(1) * us / 1000;
    while cpu::rdtsc() < end {
        core::hint::spin_loop();
    }
}

/// While a game takes every processor at 15, who is held back hardly runs,
/// whatever it is: what it does of the time it is let run tells them apart.
fn judges_by_need() -> TestResult {
    from_above(|| {
        let mut crew = Crew::new(60_000);
        // It computed for long before the game, and feeds a sound now: more
        // than a light thread of any other program may use.
        let feeds = crew.add("sound", 10, None, move |run| {
            work(300_000);
            while run.going() {
                work(2_000);
                sched::sleep_ms(25);
            }
        });
        let mut favour = Favour::new();
        // At first it is the game's; then it is in the background, with all
        // it ever ran.
        let role = |t: &Thread| if t.name == "sound" { (Role::Apart, 0) } else { by_name(t) };
        check!((0..80).any(|_| { looks(&mut favour, 1, role); feeds.run_time() > ms(320) }), "the sound's thread hardly ran");
        let calm = Arc::new(AtomicUsize::new(0));
        // It computes, and then only answers now and then.
        let turns = {
            let calm = calm.clone();
            crew.add("back", 8, None, move |run| {
                while run.going() {
                    match calm.load(SeqCst) {
                        0 => core::hint::spin_loop(),
                        _ => {
                            work(100);
                            sched::sleep_ms(10);
                        }
                    }
                }
            })
        };
        // It would take three quarters of a processor.
        let greedy = crew.add("hog", 8, None, move |run| {
            while run.going() {
                work(3_000);
                sched::sleep_ms(1);
            }
        });
        let busy = || turns.standing() == Standing::Lowered && greedy.standing() == Standing::Lowered;
        check!((0..40).any(|_| { looks(&mut favour, 1, role); busy() }), "busy threads are {:?} and {:?}", turns.standing(), greedy.standing());
        for _ in 0..2 * percpu::online().count() {
            crew.add("game", 15, None, |run| run.spin());
        }
        // Held back it is only for what it used: where the host lets a
        // processor stand still, the thread on it uses far more than it works.
        check!((0..40).any(|_| { looks(&mut favour, 1, by_name); feeds.standing() == Standing::Sounds }), "the sound's thread is {:?} beside the game", feeds.standing());
        // (The first look judges the time before `last`.)
        let mut excused = true;
        let mut last = (cpu::rdtsc(), feeds.run_time());
        for i in 0..13 {
            looks(&mut favour, 1, by_name);
            let now = (cpu::rdtsc(), feeds.run_time());
            let used = (now.1 - last.1) * 100 / (now.0 - last.0);
            let stands = feeds.standing() == Standing::Sounds;
            check!(stands || excused, "the sound's thread is {:?} in look {i}: {}", feeds.standing(), sched::whereabouts(&feeds));
            excused = used >= 20 || excused && !stands;
            last = now;
        }
        calm.store(1, SeqCst);
        check!(looks_until(&mut favour, || turns.standing() == Standing::Light), "a thread that calmed down is {:?} beside a greedy game", turns.standing());
        let mut held = 0;
        for _ in 0..20 {
            looks(&mut favour, 1, by_name);
            held += usize::from(greedy.standing() == Standing::Lowered);
        }
        check!(held >= 18, "a greedy thread was held back in {held} of 20 looks only");
        favour.end();
        check!(feeds.standing() == Standing::Own && feeds.multimedia().is_none(), "the sound's thread is {:?} after the end", feeds.standing());
        crew.finish()
    })
}

/// A thread held back that has a mutex the game wants runs as the game does.
fn lends_through_a_mutex() -> TestResult {
    from_above(|| {
        let mut crew = Crew::new(30_000);
        let m = Arc::new(Mutex::new(()));
        let step = Arc::new(AtomicUsize::new(0));
        let back = {
            let (m, step) = (m.clone(), step.clone());
            crew.add("back", 8, None, move |run| {
                let guard = m.lock();
                step.store(1, SeqCst);
                while run.going() && step.load(SeqCst) < 2 {
                    core::hint::spin_loop();
                }
                drop(guard);
                run.spin();
            })
        };
        check!(soon(|| step.load(SeqCst) == 1), "the mutex was not taken");
        let mut favour = Favour::new();
        check!(looks_until(&mut favour, || back.priority() == 3), "a busy thread runs at {}", back.priority());
        let game = {
            let m = m.clone();
            crew.add("game", 12, None, move |run| {
                drop(m.lock());
                run.wait_until(|| false);
            })
        };
        gets_to(&game, State::Blocked)?;
        runs_at(&back, 12, 2_000, "the game waits for it")?;
        looks(&mut favour, 3, by_name);
        check!(back.standing() == Standing::Lowered && back.priority() >= 12, "in the next looks it is {:?} at {}", back.standing(), back.priority());
        step.store(2, SeqCst);
        check!(eventually(2_000, || back.priority() == 3), "it runs at {} after it let go", back.priority());
        drop(favour);
        crew.finish()
    })
}

/// A thread that waited too long comes before the game for a moment, not for
/// as long as it takes it to use a time slice: one that hardly runs would be
/// there for seconds. One that sleeps between its work still gets the slice.
fn boosts_end() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(60_000);
        let game = crew.add("game", 14, Some(cpu), |run| run.spin());
        gets_to(&game, State::Running)?;
        let mut favour = Favour::new();
        for _ in 0..3 {
            let turns = Arc::new(AtomicUsize::new(0));
            let n = turns.clone();
            let light = crew.add("light", 8, Some(cpu), move |run| {
                while run.going() {
                    n.fetch_add(1, SeqCst);
                    sched::sleep_ms(50);
                }
            });
            check!(looks_until(&mut favour, || turns.load(SeqCst) > 0), "a light thread behind the game never ran");
            // (Nobody looks now, so there is no new boost.)
            runs_at(&light, 8, 1_000, "a second after its turn")?;
            check!(light.standing() == Standing::Light, "it is {:?}", light.standing());
            check!(turns.load(SeqCst) <= 10, "it had {} turns before the game", turns.load(SeqCst));
        }
        let turns = Arc::new(AtomicUsize::new(0));
        let n = turns.clone();
        crew.add("back", 8, Some(cpu), move |run| {
            while run.going() {
                let end = cpu::rdtsc() + ms(1) / 2;
                while cpu::rdtsc() < end {
                    core::hint::spin_loop();
                }
                n.fetch_add(1, SeqCst);
                sched::sleep_us(500);
            }
        });
        let most = AtomicUsize::new(0);
        let more = || {
            most.fetch_max(turns.swap(0, SeqCst), SeqCst);
            most.load(SeqCst) >= 3
        };
        check!(looks_until(&mut favour, more), "one that works and sleeps got {} turns at most", most.load(SeqCst));
        drop(favour);
        crew.finish()
    })
}

/// One that waited too long and then waits for a mutex lends what it has to
/// the holder until that lets go.
fn boosts_are_lent() -> TestResult {
    from_above(|| {
        let cpu = last_cpu();
        let mut crew = Crew::new(30_000);
        let (m, step) = (Arc::new(Mutex::new(())), Arc::new(AtomicUsize::new(0)));
        // No thread of the background, so it gets no boost of its own.
        let holder = {
            let (m, step) = (m.clone(), step.clone());
            crew.add("holder", 1, Some(cpu), move |run| {
                let guard = m.lock();
                step.store(1, SeqCst);
                run.wait_until(|| step.load(SeqCst) == 2);
                let end = cpu::rdtsc() + ms(20);
                while cpu::rdtsc() < end {
                    core::hint::spin_loop();
                }
                drop(guard);
            })
        };
        check!(soon(|| step.load(SeqCst) == 1), "the mutex was not taken");
        let game = crew.add("game", 14, Some(cpu), |run| run.spin());
        gets_to(&game, State::Running)?;
        let light = {
            let (m, step) = (m.clone(), step.clone());
            crew.add("light", 8, Some(cpu), move |_| {
                // Longer than a boost lasts, which is looked at when it goes
                // to sleep: the next time is at the mutex.
                sched::sleep_ms(45);
                step.store(2, SeqCst);
                drop(m.lock());
                step.store(3, SeqCst);
            })
        };
        let mut favour = Favour::new();
        check!(looks_until(&mut favour, || step.load(SeqCst) >= 2), "a light thread behind the game never ran");
        check!(eventually(2_000, || step.load(SeqCst) == 3), "the holder is at {}, who waits for it at {}", holder.priority(), light.priority());
        drop(favour);
        crew.finish()
    })
}

/// A game that takes all it can get at 15, on every processor, and pretends:
/// each thread in the background still runs, soon and again and again, and
/// the game has nearly everything.
fn starves_nobody() -> TestResult {
    from_above(|| behind_a_game(false))
}

/// So it is while a more important thread never gives up one of the
/// processors: who waits there with a boost has to go to another.
fn gets_past_a_busy_processor() -> TestResult {
    from_above(|| behind_a_game(true))
}

fn behind_a_game(busy: bool) -> TestResult {
    const BACK: usize = 24;
    let mut crew = Crew::new(60_000);
    for _ in 0..2 * percpu::online().count() {
        crew.add("game", 15, None, |run| run.spin());
    }
    let cpus = percpu::online().count() - usize::from(busy);
    if cpus == 0 {
        return crew.finish();
    }
    let gaps: Arc<[AtomicU64; BACK]> = Arc::new([const { AtomicU64::new(0) }; BACK]);
    // What they work, as they see it themselves: a processor that the host
    // lets stand still is nobody's, but its clock goes on.
    let work = Arc::new(AtomicU64::new(0));
    let back: Vec<_> = (0..BACK)
        .map(|i| {
            let (gaps, work) = (gaps.clone(), work.clone());
            crew.add("back", [1, 4, 6, 8, 10, 14][i % 6], None, move |run| {
                let mut last = cpu::rdtsc();
                while run.going() {
                    let now = cpu::rdtsc();
                    gaps[i].fetch_max(now - last, SeqCst);
                    if now - last < ms(1) {
                        work.fetch_add(now - last, SeqCst);
                    }
                    last = now;
                }
            })
        })
        .collect();
    if busy {
        crew.add("above", 16, Some(last_cpu()), |run| run.spin());
    }
    let mut favour = Favour::new();
    looks(&mut favour, 5, by_name);
    gaps.iter().for_each(|g| g.store(0, SeqCst));
    let before: Vec<u64> = back.iter().map(|t| t.run_time()).collect();
    work.store(0, SeqCst);
    let start = cpu::rdtsc();
    let interval = looks(&mut favour, 40, by_name);
    let (took, worked) = (cpu::rdtsc() - start, work.load(SeqCst));
    let ran: Vec<u64> = back.iter().zip(&before).map(|(t, b)| t.run_time() - b).collect();
    let places: Vec<String> = back.iter().map(|t| sched::whereabouts(t)).collect();
    drop(favour);
    crew.finish()?;
    // As `favour` says, with three looks' grace; an interval the host
    // made longer counts as it was.
    let slices = 3 * cpus;
    let bound = interval * (4 + BACK.div_ceil(slices) as u64);
    let to_ms = |t: u64| t / ms(1);
    for (i, (g, r)) in gaps.iter().zip(&ran).enumerate() {
        check!(*r > 0, "thread {i} in the background never ran in {} ms: {}", to_ms(took), places[i]);
        check!(g.load(SeqCst) <= bound, "thread {i} in the background waited {} ms; {} ms are the most", to_ms(g.load(SeqCst)), to_ms(bound));
    }
    // A tenth is theirs, and what each time slice is longer than it should be.
    let share = worked * 100 / (took * percpu::online().count() as u64);
    check!(share <= 15, "the background had {share} % of the processors");
    Ok(())
}

/// Threads that come and go, spin, sleep and share mutexes, with roles,
/// priorities and multimedia tasks that change all the time: none is left
/// out, and in the end each stands where it belongs.
fn random_loads() -> TestResult {
    from_above(|| {
        for seed in 1..=3 {
            random_load(seed).map_err(|e| format!("seed {seed}: {e}"))?;
        }
        Ok(())
    })
}

fn random_load(seed: u64) -> TestResult {
    let mut rng = Rng(seed * 0x9E37_79B9_7F4A_7C15);
    let mut crew = Crew::new(60_000);
    let locks: Arc<[Mutex<u64>; 3]> = Arc::new([const { Mutex::new(0) }; 3]);
    let turns: Vec<Arc<AtomicU64>> = (0..30).map(|_| Arc::new(AtomicU64::new(0))).collect();
    let threads: Vec<_> = turns
        .iter()
        .map(|turn| {
            let (locks, turn, mut rng) = (locks.clone(), turn.clone(), Rng(rng.below(1 << 40) as u64 | 1));
            let base = 1 + rng.below(15);
            crew.add("random", base as u8, None, move |run| {
                while run.going() {
                    let guard = (rng.below(3) == 0).then(|| locks[rng.below(3)].lock());
                    let end = cpu::rdtsc() + ms(1) * rng.below(40) as u64 / 10;
                    while cpu::rdtsc() < end {
                        core::hint::spin_loop();
                    }
                    drop(guard);
                    if rng.below(2) == 0 {
                        sched::sleep_us(rng.below(5_000) as u64);
                    }
                    turn.fetch_add(1, SeqCst);
                }
            })
        })
        .collect();
    let roles = [Role::Apart, Role::Served, Role::Background, Role::Background, Role::Sounding];
    let mut favour = Favour::new();
    for round in 0..15u64 {
        for _ in 0..8 {
            let t = &threads[rng.below(30)];
            match rng.below(3) {
                0 => sched::set_base_priority(t, 1 + rng.below(15) as u8),
                1 => sched::set_multimedia(t, Some(16 + rng.below(8) as u8)),
                _ => sched::set_multimedia(t, None),
            }
        }
        // (Roles last for a few looks, or none would ever be heavy.)
        let role = |t: &Thread| match t.name.as_str() {
            "random" => (roles[((t.id / 4 + round / 5) % 5) as usize], t.id % 3),
            _ => (Role::Apart, 0),
        };
        looks(&mut favour, 1, role);
    }
    favour.end();
    let after: Vec<u64> = turns.iter().map(|t| t.load(SeqCst)).collect();
    for t in &threads {
        sched::set_multimedia(t, None);
        check!(t.standing() == Standing::Own, "{} is {:?} after the end", t.id, t.standing());
        // (More while somebody waits for its mutex.)
        runs_at(t, t.base_priority(), 5_000, "after the end")?;
    }
    for (i, (turn, was)) in turns.iter().zip(after).enumerate() {
        // Up to the balancer's boost: hogs of a higher priority are its own.
        check!(eventually(15_000, || turn.load(SeqCst) > was), "thread {i} does not go on: {}", sched::whereabouts(&threads[i]));
    }
    crew.finish()
}

// ------------------------------------------------------ which program? --

/// A key of the user's that these tests change, and put back.
struct Setting {
    key: KeyObject,
    name: Vec<u16>,
}

impl Setting {
    fn new(path: &str, name: &str) -> Result<Setting, String> {
        let key = crate::net::config::create_path(path).ok_or("no key")?;
        Ok(Setting { key, name: name.encode_utf16().collect() })
    }

    fn set(&self, value: u32) -> TestResult {
        registry::set_value(&self.key, &self.name, 4, &value.to_le_bytes()).map_err(failed("a value"))
    }

    fn clear(&self) {
        let _ = registry::delete_value(&self.key, &self.name);
    }
}

impl Drop for Setting {
    fn drop(&mut self) {
        self.clear();
    }
}

fn failed(what: &str) -> impl Fn(NtStatus) -> String {
    move |e| format!("{what}: {e:#x}")
}

/// The window in front, as long as this lives.
struct Front(u32);

impl Front {
    fn new(w: &Window) -> Front {
        Front(core::mem::replace(&mut WM.lock().foreground, w.handle as u32))
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        WM.lock().foreground = self.0;
    }
}

fn place(w: &Window, r: [i32; 4]) -> TestResult {
    WM.lock().set_pos(w.handle, Some(r), Some(r), None).map_err(failed("a window's place"))
}

/// A program that presents again and again: Game Mode has it, or not.
struct Playing {
    p: Presenter,
    serial: u64,
}

impl Playing {
    fn new(stage: &Stage, w: &Window) -> Result<Playing, String> {
        Ok(Playing { p: stage.chain(w)?, serial: 0 })
    }

    /// Presents until `cond` holds, for at most five seconds.
    fn until(&mut self, cond: impl Fn() -> bool) -> Result<bool, String> {
        for _ in 0..250 {
            self.serial += 1;
            self.p.present(self.serial, 0, (0, 0)).map_err(failed("PRESENT"))?;
            if cond() {
                return Ok(true);
            }
            sched::sleep_ms(20);
        }
        Ok(false)
    }

    /// Presents for half a second, which is long enough for it to be found.
    fn for_a_while(&mut self) -> TestResult {
        for _ in 0..25 {
            self.until(|| true)?;
            sched::sleep_ms(20);
        }
        Ok(())
    }
}

fn game() -> Option<u64> {
    gamemode::game().map(|g| g.pid)
}

fn which_program() -> TestResult {
    let (w, h) = wm::screen();
    let all = [0, 0, w, h];
    let stage = Stage::new()?;
    let pid = stage.program.pid();
    let path = crate::proc::find(pid).ok_or("no process")?.image_path();
    let switch = Setting::new("\\Registry\\User\\.DEFAULT\\Software\\Microsoft\\GameBar", "AutoGameModeEnabled")?;
    let list = Setting::new("\\Registry\\User\\.DEFAULT\\Software\\OpOS\\GameMode\\Programs", &path)?;
    let window = stage.window()?;
    let other = stage.window()?;
    let mut play = Playing::new(&stage, &window)?;

    // In front, but only a part of the screen.
    let front = Front::new(&window);
    play.for_a_while()?;
    check!(game().is_none(), "a small window is a game");
    // It covers the screen.
    place(&window, all)?;
    check!(play.until(|| game() == Some(pid))?, "a window over the whole screen is no game");
    check!(gamemode::plays(pid), "the game does not play");
    // Smaller again, by a row.
    place(&window, [0, 0, w, h - 1])?;
    check!(play.until(|| game().is_none())?, "a window that leaves a row free is still a game");
    // The list says always, then never.
    list.set(1)?;
    check!(play.until(|| game() == Some(pid))?, "a program that is always a game is none in a window");
    list.set(0)?;
    check!(play.until(|| game().is_none())?, "a program that is never a game is one");
    place(&window, all)?;
    play.for_a_while()?;
    check!(game().is_none(), "a program that is never a game is one over the whole screen");
    list.clear();
    check!(play.until(|| game() == Some(pid))?, "without the list's word it is no game");
    // The switch.
    switch.set(0)?;
    check!(play.until(|| game().is_none())?, "a game with Game Mode off");
    switch.set(1)?;
    check!(play.until(|| game() == Some(pid))?, "no game with Game Mode on");
    // Another window in front, which shows no chain.
    let second = Front::new(&other);
    check!(play.until(|| game().is_none())?, "a game that is not in front");
    drop(second);
    check!(play.until(|| game() == Some(pid))?, "no game when it is in front again");
    // Task Manager's window in front, for longer than a game may be quiet.
    let tasks = Stage::of(Program::named("taskmgr.exe")?)?;
    let manager = tasks.window()?;
    let third = Front::new(&manager);
    check!(!eventually(11_000, || game() != Some(pid)), "Task Manager in front ends the game");
    drop((third, manager, tasks));
    check!(play.until(|| game() == Some(pid))?, "no game after Task Manager");
    // The desktop's launcher in front, then Task Manager's window from it.
    let desktop = Compositor::new()?;
    let launcher = desktop.0.window()?;
    let tasks = Stage::of(Program::named("taskmgr.exe")?)?;
    let manager = tasks.window()?;
    let front_too = Front::new(&launcher);
    let stays = !eventually(1_000, || game() != Some(pid));
    let last = Front::new(&manager);
    let still = !eventually(1_000, || game() != Some(pid));
    drop((last, front_too));
    check!(stays, "the desktop's own window in front ends the game");
    check!(still, "Task Manager opened from the desktop ends the game");
    drop((launcher, desktop, manager, tasks));
    check!(play.until(|| game() == Some(pid))?, "no game after the desktop");
    // Hidden.
    let show = |on: bool| {
        if let Some(w) = WM.lock().get_mut(window.handle) {
            w.style = if on { w.style | WS_VISIBLE } else { w.style & !WS_VISIBLE };
        }
    };
    show(false);
    check!(play.until(|| game().is_none())?, "a hidden game");
    show(true);
    check!(play.until(|| game() == Some(pid))?, "no game when it is seen again");
    // It stops to present.
    check!(eventually(13_000, || game().is_none()), "a game without a picture for 13 s");
    check!(play.until(|| game() == Some(pid))?, "no game when it goes on");
    // Nobody in front, as between two windows; then another program.
    drop(front);
    check!(!eventually(1_000, || game() != Some(pid)), "nobody in front ends the game");
    let elsewhere = Stage::new()?;
    let window_there = elsewhere.window()?;
    let front = Front::new(&window_there);
    check!(play.until(|| game().is_none())?, "a game after another program took the front");
    drop((front, window_there, elsewhere));
    // Closed: nothing is held back any more.
    drop((play, window, other, stage));
    check!(soon(|| gamemode::role(pid).is_none()), "the table has a program that ended");
    Ok(())
}

/// The roles while a game plays and after it, and that the desktop is none.
fn who_is_what() -> TestResult {
    let (w, h) = wm::screen();
    let desktop = Compositor::new()?;
    let owner = desktop.0.program.pid();
    let stage = Stage::new()?;
    let back = Stage::new()?;
    let (pid, behind) = (stage.program.pid(), back.program.pid());
    let own = desktop.0.window()?;
    place(&own, [0, 0, w, h])?;
    let mut picture = Playing::new(&desktop.0, &own)?;
    let front = Front::new(&own);
    picture.for_a_while()?;
    check!(game().is_none(), "the desktop is a game");
    drop((front, picture));

    let manager = Program::named("taskmgr.exe")?;
    let window = stage.window()?;
    place(&window, [0, 0, w, h])?;
    let mut play = Playing::new(&stage, &window)?;
    let front = Front::new(&window);
    // (Nobody asks SHOWN here: the compositor's hold is not this test's.)
    check!(play.until(|| game() == Some(pid))?, "no game");
    let role = |pid| gamemode::role(pid);
    check!(role(pid) == Some(Role::Apart), "the game is {:?}", role(pid));
    check!(role(behind) == Some(Role::Background), "another program is {:?}", role(behind));
    check!(role(owner) == Some(Role::Served), "the desktop is {:?}", role(owner));
    check!(role(manager.pid()) == Some(Role::Served), "Task Manager is {:?}", role(manager.pid()));
    // Its own dialog in front, small as it is, is the game's too; another
    // program's window is not, whoever it says is its owner.
    let dialog = stage.window()?;
    let foreign = back.window()?;
    for d in [&dialog, &foreign] {
        WM.lock().get_mut(d.handle).ok_or("no window")?.owner = window.handle as u32;
    }
    let since = gamemode::game().ok_or("no game")?.since;
    let asks = Front::new(&dialog);
    play.for_a_while()?;
    check!(gamemode::game().is_some_and(|g| (g.pid, g.since) == (pid, since)), "a game's dialog ended it");
    drop(asks);
    let claims = Front::new(&foreign);
    check!(play.until(|| game().is_none())?, "another program's window belongs to the game");
    drop((claims, foreign, dialog));
    check!(play.until(|| game() == Some(pid))?, "no game after the dialogs");
    // What the user starts from the shell may open, until it has had its time.
    let compositor = crate::proc::find(owner).ok_or("no process")?;
    let shell = Program::started_by("spin.exe", &compositor)?;
    check!(play.until(|| role(shell.pid()) == Some(Role::Served))?, "the shell is {:?}", role(shell.pid()));
    let opens = Program::started_by("spin.exe", &shell.process)?;
    check!(play.until(|| role(opens.pid()) == Some(Role::Opening))?, "what the shell started is {:?}", role(opens.pid()));
    opens.run();
    check!(play.until(|| role(opens.pid()) == Some(Role::Background))?, "what the shell started is {:?} after 5 s of computing", role(opens.pid()));
    drop((opens, shell, compositor));
    // One that the game itself started is the game's, but for Task Manager.
    let parent = crate::proc::find(pid).ok_or("no process")?;
    let own_manager = Program::started_by("taskmgr.exe", &parent)?;
    let helper = Program::started_by("spin.exe", &parent)?;
    check!(play.until(|| role(own_manager.pid()) == Some(Role::Served) && role(helper.pid()) == Some(Role::Apart))?, "what the game started is {:?} and {:?}", role(own_manager.pid()), role(helper.pid()));
    drop((own_manager, helper));
    drop(front);
    // Another has the front: now it is held back, and the others are not.
    let next = back.window()?;
    let ahead = Front::new(&next);
    check!(play.until(|| game().is_none())?, "a game that is not in front");
    check!(soon(|| role(pid) == Some(Role::Background)), "a game that left the front is {:?}", role(pid));
    check!(role(behind).is_none(), "another program is {:?} after the game", role(behind));
    drop((ahead, next));
    // One that the game started has it: that is the program in front, with
    // what it started itself, and no background.
    let child = Stage::of(Program::started_by("spin.exe", &parent)?)?;
    let grandchild = Program::started_by("spin.exe", &child.program.process)?;
    let other_child = Program::started_by("spin.exe", &parent)?;
    let next = child.window()?;
    let ahead = Front::new(&next);
    check!(soon(|| role(other_child.pid()) == Some(Role::Background)), "a program of the game that left the front is {:?}", role(other_child.pid()));
    check!(role(pid) == Some(Role::Background), "a game behind its child is {:?}", role(pid));
    let (c, g) = (role(child.program.pid()), role(grandchild.pid()));
    check!(c.is_none() && g.is_none(), "the program in front is {c:?}, and one that it started {g:?}");
    drop((ahead, next, other_child, grandchild, child));
    let front = Front::new(&window);
    check!(play.until(|| game() == Some(pid))?, "no game when it is in front again");
    drop(front);
    drop((play, window, stage));
    check!(soon(|| game().is_none() && role(pid).is_none()), "the game ended and is {:?}", role(pid));
    Ok(())
}

/// Pictures inside the window in front that are not what makes it a game:
/// another program's, and a small one of its own.
fn other_pictures() -> TestResult {
    let (w, h) = wm::screen();
    let all = [0, 0, w, h];
    let (stage, other) = (Stage::new()?, Stage::new()?);
    let (pid, foreign) = (stage.program.pid(), other.program.pid());
    let window = stage.window()?;
    place(&window, all)?;
    let front = Front::new(&window);
    // Another program's window over all of it.
    let guest = other.window_in(window.handle)?;
    place(&guest, all)?;
    let mut shows = Playing::new(&other, &guest)?;
    shows.for_a_while()?;
    check!(game().is_none(), "{:?} is a game: {foreign} shows its pictures in {pid}'s window", game());
    // The program itself, with the other's among its own, and a small window
    // of its own whose picture always comes last.
    let small = stage.window_in(window.handle)?;
    place(&small, [10, 10, 74, 58])?;
    let (mut play, mut beside) = (Playing::new(&stage, &window)?, Playing::new(&stage, &small)?);
    let mut next = |shows: &mut Playing| -> TestResult {
        play.until(|| true)?;
        shows.until(|| true)?;
        beside.until(|| true)?;
        sched::sleep_ms(20);
        Ok(())
    };
    for _ in 0..250 {
        next(&mut shows)?;
        if game() == Some(pid) {
            break;
        }
    }
    let since = gamemode::game().filter(|g| g.pid == pid).ok_or("no game beside other pictures")?.since;
    for i in 0..100 {
        next(&mut shows)?;
        let now = gamemode::game().map(|g| (g.pid, g.since));
        check!(now == Some((pid, since)), "after {i} pictures the game is {now:?}, not {pid} since {since}");
    }
    // Without the large one it is a program with a small picture.
    drop(play);
    if let Some(w) = WM.lock().get_mut(window.handle) {
        w.client = [0, 0, w.client[2], w.client[3] - 1];
    }
    check!(beside.until(|| game().is_none())?, "a small picture is a game");
    drop(front);
    Ok(())
}

/// A shell that comes while a window covers the screen is told so, once.
fn tells_a_new_shell() -> TestResult {
    let (w, h) = wm::screen();
    let (stage, desktop) = (Stage::new()?, Stage::new()?);
    let window = stage.window()?;
    place(&window, [0, 0, w, h])?;
    let front = Front::new(&window);
    let look = || gamemode::full_screen(&WM.lock());
    look();
    let shell = desktop.window()?;
    let msg = {
        let mut m = WM.lock();
        m.shell_hooks.push(shell.handle as u32);
        core::mem::replace(&mut m.shell_msg, 0xC123)
    };
    let told = || -> Result<Vec<(u64, u64)>, String> {
        let q = WM.lock().get(shell.handle).ok_or("no window")?.queue.clone();
        let mut all = Vec::new();
        let any = Filter { hwnds: None, min: 0, max: 0, kinds: 0, paint: false };
        while let Got::Posted(m) = queue::peek(&q, &any, true, false, false, 0).map_err(failed("its messages"))? {
            if m.message == 0xC123 {
                all.push((m.wparam, m.lparam as u64));
            }
        }
        Ok(all)
    };
    let result = (|| {
        look();
        look();
        let first = told()?;
        check!(first == [(HSHELL_OPOS_FULLSCREEN, window.handle)], "a new shell heard {first:x?}");
        drop(front);
        look();
        let then = told()?;
        check!(then == [(HSHELL_OPOS_FULLSCREEN, 0)], "after the window left the front it heard {then:x?}");
        Ok(())
    })();
    WM.lock().shell_msg = msg;
    result
}
