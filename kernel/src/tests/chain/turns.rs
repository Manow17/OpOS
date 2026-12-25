//! Turns, with a clock made up by the test.

use super::super::gpu::rig::Random;
use super::{TestResult, check};
use crate::gpu::chain::turns::{Present, Rect, Refused, Turns};
use alloc::vec;
use alloc::vec::Vec;

fn present(serial: u64, interval: u32) -> Present {
    Present { serial, buffer: serial as u32 % 3, interval, flips: true, damage: Vec::new() }
}

/// Accepts a present that is ready in frame `now`.
fn put(t: &mut Turns, p: Present, now: u64) -> bool {
    let serial = p.serial;
    let taken = t.accept(p).is_ok();
    t.ready(serial, now);
    taken && t.advance(now)
}

fn shows(t: &mut Turns) -> u64 {
    t.look().map_or(0, |p| p.serial)
}

/// A picture stays for its frames, counted from the first it is seen in.
pub fn by_interval() -> TestResult {
    let mut t = Turns::default();
    check!(t.next().is_none() && shows(&mut t) == 0 && !t.used());
    // Drawn in the middle of frame 10: seen in 11 and 12.
    check!(put(&mut t, present(1, 2), 10));
    check!(!put(&mut t, present(2, 1), 11));
    check!(!put(&mut t, present(3, 1), 11));
    check!(t.next() == Some(13));
    check!(!t.advance(12) && shows(&mut t) == 1 && t.free() == 0);
    // It was ready before the frame began, so it is seen in 13 itself.
    check!(t.advance(13) && shows(&mut t) == 2 && t.next() == Some(14));
    check!(t.advance(14) && shows(&mut t) == 3 && t.next().is_none());
    // A clock that is late skips no picture.
    check!(!put(&mut t, present(4, 1), 14) && !put(&mut t, present(5, 1), 14));
    check!(t.advance(20) && shows(&mut t) == 4);
    check!(!t.advance(20) && t.advance(21) && shows(&mut t) == 5);
    // Of those with interval 0 the newest wins, at once; the last of them
    // makes way at once too.
    let mut t = Turns::default();
    for serial in 1..=3 {
        check!(put(&mut t, present(serial, 0), 5) && shows(&mut t) == serial);
    }
    check!(put(&mut t, present(4, 3), 5) && shows(&mut t) == 4);
    // But one with an interval stays.
    check!(!put(&mut t, present(5, 0), 5) && !put(&mut t, present(6, 0), 6));
    check!(t.next() == Some(9) && t.advance(9) && shows(&mut t) == 6);
    // The longest interval there is, at the end of all time.
    let mut t = Turns::default();
    check!(put(&mut t, present(u64::MAX - 1, u32::MAX), u64::MAX - 5));
    check!(!put(&mut t, present(u64::MAX, u32::MAX), u64::MAX - 1) && t.next() == Some(u64::MAX));
    check!(t.advance(u64::MAX) && shows(&mut t) == u64::MAX);
    Ok(())
}

/// Presents keep their order, whichever is ready first; four wait.
pub fn in_order() -> TestResult {
    let mut t = Turns::default();
    for serial in [3, 5, 6, 9] {
        check!(t.accept(present(serial, 0)).is_ok());
    }
    check!(t.accept(present(10, 0)) == Err(Refused::Full));
    for old in [0, 3, 8, 9] {
        check!(t.accept(present(old, 0)) == Err(Refused::Serial), "serial {old} after 9");
    }
    for serial in [5, 6, 9, 4, 10] {
        t.ready(serial, 1);
    }
    check!(!t.advance(100) && t.next().is_none() && shows(&mut t) == 0, "a present passed one that is not ready");
    t.ready(3, 100);
    check!(t.advance(100) && shows(&mut t) == 9 && t.free() == 6);
    // The compositor lets go of what it was told of, no more.
    check!(!t.release(10) && t.release(8) && t.free() == 6);
    check!(put(&mut t, present(11, 0), 101) && t.withheld() && t.free() == 8);
    check!(t.release(9) && t.free() == 9 && !t.held());
    // It asks again, and has it again.
    check!(shows(&mut t) == 11 && t.held() && t.release(11) && !t.held());
    check!(shows(&mut t) == 11 && t.held());
    // The end: nothing waits, but what it holds stays held.
    check!(t.accept(present(12, 0)).is_ok());
    t.end();
    check!(t.look().is_none() && t.next().is_none() && t.free() == 10);
    check!(t.release(11) && t.free() == 12);
    Ok(())
}

pub fn what_changed() -> TestResult {
    let mut t = Turns::default();
    let with = |serial, damage: &[Rect]| Present { damage: damage.to_vec(), ..present(serial, 0) };
    let looks = |t: &mut Turns| t.look().map(|p| p.damage).unwrap_or_default();
    let (a, b, all) = ([0, 0, 8, 8], [2, 2, 4, 4], Vec::<Rect>::new());
    // Nothing is known before the first.
    check!(put(&mut t, with(1, &[a]), 0) && looks(&mut t) == all);
    // The compositor has the first: what came since then is enough.
    check!(t.release(1) && put(&mut t, with(2, &[b]), 0) && looks(&mut t) == vec![b]);
    check!(put(&mut t, with(3, &[[9, 9, 10, 10]]), 0) && looks(&mut t) == vec![b, [9, 9, 10, 10]]);
    // One rectangle covers another.
    check!(put(&mut t, with(4, &[a]), 0) && looks(&mut t) == vec![[9, 9, 10, 10], a]);
    check!(t.release(3) && looks(&mut t) == vec![a]);
    // Everything, until it is released.
    check!(put(&mut t, present(5, 0), 0) && put(&mut t, with(6, &[b]), 0) && looks(&mut t) == all);
    check!(t.release(5) && looks(&mut t) == vec![b]);
    // More than a call can say.
    let many: Vec<Rect> = (0..16).map(|i| [i, 20, i + 1, 21]).collect();
    check!(t.release(6) && put(&mut t, with(7, &many), 0) && looks(&mut t) == many);
    check!(put(&mut t, with(8, &[a]), 0) && looks(&mut t) == all);
    // Another compositor knows nothing.
    check!(t.release(7) && put(&mut t, with(9, &[a]), 0));
    t.forget();
    check!(!t.held() && looks(&mut t) == all);
    Ok(())
}

/// The side of the model's pictures, in squares.
const SIDE: usize = 8;
type Canvas = [u64; SIDE * SIDE];

fn draw(to: &mut Canvas, from: &Canvas, damage: &[Rect]) {
    let whole = [0, 0, SIDE as i32, SIDE as i32];
    let all = [whole];
    for r in if damage.is_empty() { &all[..] } else { damage } {
        for y in r[1] as usize..r[3] as usize {
            for x in r[0] as usize..r[2] as usize {
                to[y * SIDE + x] = from[y * SIDE + x];
            }
        }
    }
}

/// What the model knows of a present.
struct Known {
    serial: u64,
    interval: u32,
    flips: bool,
    ready: Option<u64>,
    /// When its turn came, and until when it stays.
    turn: Option<(u64, u64)>,
    canvas: Canvas,
}

/// Random presents, points, frames and compositors, against turns worked
/// out from the start each time; a compositor that draws only what it is
/// told has changed always has the whole picture.
pub fn like_a_model() -> TestResult {
    for seed in 1..=60u64 {
        one_model(&mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)))?;
    }
    Ok(())
}

fn one_model(random: &mut Random) -> TestResult {
    let mut t = Turns::default();
    let mut all: Vec<Known> = Vec::new();
    let mut canvas: Canvas = [0; SIDE * SIDE];
    let mut screen: Canvas = [0; SIDE * SIDE];
    let (mut now, mut told, mut kept, mut released, mut freed) = (0u64, 0u64, 0u64, 0u64, 0u64);
    // Those the screen reads itself.
    let mut scanned: Vec<u64> = Vec::new();
    for _ in 0..400 {
        match random.below(11) {
            0..=2 => {
                let serial = all.last().map_or(0, |k| k.serial) + 1 + random.below(3) as u64;
                let damage: Vec<Rect> = (0..random.below(4))
                    .map(|_| {
                        let (x, y) = (random.below(SIDE), random.below(SIDE));
                        let (w, h) = (1 + random.below(SIDE - x), 1 + random.below(SIDE - y));
                        [x as i32, y as i32, (x + w) as i32, (y + h) as i32]
                    })
                    .collect();
                let interval = random.below(4) as u32;
                let flips = random.below(4) > 0;
                let waiting = all.iter().filter(|k| k.turn.is_none()).count();
                let taken = t.accept(Present { serial, buffer: 0, interval, flips, damage: damage.clone() });
                check!(taken.is_ok() == (waiting < 4), "{waiting} wait, and {serial}: {taken:?}");
                if taken.is_ok() {
                    draw(&mut canvas, &[serial; SIDE * SIDE], &damage);
                    all.push(Known { serial, interval, flips, ready: None, turn: None, canvas });
                }
            }
            3 | 4 => {
                let waiting: Vec<usize> = (0..all.len()).filter(|&i| all[i].ready.is_none()).collect();
                if !waiting.is_empty() {
                    let k = &mut all[waiting[random.below(waiting.len())]];
                    k.ready = Some(now);
                    t.ready(k.serial, now);
                }
            }
            5 | 6 => now += 1,
            7 => {
                let up_to = released + random.below((told - released) as usize + 2) as u64;
                check!(t.release(up_to) == (up_to <= told));
                if up_to <= told {
                    released = up_to;
                    kept = kept.max(up_to);
                }
            }
            8 => {
                let serial = told.saturating_sub(random.below(2) as u64);
                let may = told > kept && serial == told && all.iter().any(|k| k.serial == serial && k.flips);
                check!(t.scan(serial, 0) == may, "serial {serial}, of {told} told and {kept} kept");
                if may {
                    scanned.push(serial);
                }
            }
            9 if !scanned.is_empty() => t.scan_over(scanned.swap_remove(random.below(scanned.len()))),
            _ if random.below(10) == 0 => {
                t.forget();
                (told, kept, released) = (0, 0, 0);
                screen = [0; SIDE * SIDE];
            }
            _ => {}
        }
        t.advance(now);
        // The model: each has its turn when it is ready and the one before
        // it has stayed.
        let mut free_from = Some(0);
        for k in &mut all {
            let (Some(from), Some(ready)) = (free_from, k.ready) else { break };
            let turn = from.max(ready);
            if turn > now {
                break;
            }
            // A turn that has come stays as it was.
            let turn = k.turn.map_or(now, |t| t.0);
            let seen = if ready == turn { turn + 1 } else { turn };
            let until = if k.interval == 0 { turn } else { seen + u64::from(k.interval) };
            k.turn = Some((turn, until));
            free_from = Some(until);
        }
        let had: Vec<&Known> = all.iter().filter(|k| k.turn.is_some()).collect();
        let current = had.last();
        if random.below(3) == 0 {
            let picture = t.look();
            check!(picture.as_ref().map(|p| p.serial) == current.map(|k| k.serial), "frame {now}: another picture shows");
            if let (Some(p), Some(k)) = (picture, current) {
                draw(&mut screen, &k.canvas, &p.damage);
                check!(screen == k.canvas, "frame {now}, serial {}: the damage lacks something", p.serial);
                if told <= kept {
                    kept = p.serial - 1;
                }
                (told, released) = (p.serial, released.min(p.serial - 1));
            }
        }
        let left = had.len().checked_sub(2).map_or(0, |i| had[i].serial);
        let free = if told > kept { left.min(kept) } else { left };
        let free = scanned.iter().fold(free, |free, s| free.min(s - 1));
        check!(t.on_screen() != scanned.is_empty());
        check!(t.free() == free, "frame {now}: free up to {}, not {free}", t.free());
        check!(free >= freed, "a picture that was free is not");
        freed = free;
    }
    Ok(())
}
