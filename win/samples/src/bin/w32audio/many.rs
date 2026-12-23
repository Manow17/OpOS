//! As many streams and sessions as there may be, and handles closed in
//! every order.

use crate::nt::{self, Device, Event, INSUFFICIENT_RESOURCES, LONG_MS, SUCCESS, View, check, close, gives};
use crate::player::{Player, format};
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

fn session(n: usize) -> [u8; 16] {
    let mut id = [0xA5; 16];
    id[..2].copy_from_slice(&(n as u16).to_le_bytes());
    id
}

/// All the streams there may be play at once, in all the sessions.
pub fn limit() {
    let mut all: Vec<Player> = (0..abi::MAX_STREAMS).map(|n| Player::new(960, session(n % abi::MAX_SESSIONS))).collect();
    let refused = Device::try_open(abi::STREAM);
    check(matches!(refused, Err(INSUFFICIENT_RESOURCES)), format_args!("one stream too many"));
    for p in &all {
        p.fill(960);
        p.start();
    }
    for (n, p) in all.iter().enumerate() {
        while p.info().played < 960 {
            if !check(p.event.wait(LONG_MS), format_args!("stream {n} does not play")) {
                return;
            }
        }
    }
    // One goes, one comes; but every session is in use.
    all.pop();
    let s = Device::open(abi::STREAM);
    let try_session = |n| s.ask::<abi::StreamOpened>(abi::FORMAT, format(960, session(n)).as_bytes()).map(|o| close(o.section));
    check(try_session(abi::MAX_SESSIONS) == Err(INSUFFICIENT_RESOURCES), format_args!("one session too many"));
    let control = Device::open(abi::CONTROL);
    let name = |n| control.tell(abi::NAME_SESSION, &abi::SessionName { id: session(n), name: [0; 64] });
    gives(name(abi::MAX_SESSIONS), INSUFFICIENT_RESOURCES, format_args!("naming one session too many"));
    // The refused stream may still have a session that is there; one that
    // nobody plays in makes room.
    drop(all);
    check(try_session(3).is_ok(), format_args!("a stream after a refused session"));
    for n in abi::MAX_SESSIONS..3 * abi::MAX_SESSIONS {
        gives(name(n), SUCCESS, format_args!("naming session {n}"));
    }
    let (head, sessions) = control.list::<abi::Levels, abi::Session>(abi::LEVELS, abi::MAX_SESSIONS);
    check(head.count as usize == abi::MAX_SESSIONS && sessions.iter().any(|s| s.id == session(3)), format_args!("{} sessions", head.count));
}

/// Every order of `n` things (Heap's way).
fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(k: usize, order: &mut Vec<usize>, all: &mut Vec<Vec<usize>>) {
        if k <= 1 {
            all.push(order.clone());
            return;
        }
        for i in 0..k {
            go(k - 1, order, all);
            let with = if k.is_multiple_of(2) { i } else { 0 };
            order.swap(with, k - 1);
        }
    }
    let mut all = Vec::new();
    go(n, &mut (0..n).collect(), &mut all);
    all.sort();
    all.dedup();
    all
}

/// A section's handle, closed when dropped.
struct Section(u64);

impl Drop for Section {
    fn drop(&mut self) {
        close(self.0);
    }
}

fn drop_in(order: &[usize], mut things: Vec<Option<Box<dyn core::any::Any>>>) {
    for &i in order {
        things[i] = None;
        nt::sleep(u32::from(i == 0));
    }
}

/// A stream's handle, its section, view and event, stopped and running.
pub fn orders() {
    for running in [false, true] {
        for order in permutations(4) {
            let s = Device::open(abi::STREAM);
            let opened: abi::StreamOpened = s.get(abi::FORMAT, format(4_800, [0; 16]).as_bytes());
            let (view, event) = (View::new(opened.section), Event::new());
            gives(s.tell(abi::EVENT, &event.0), SUCCESS, format_args!("EVENT"));
            if running {
                gives(s.bare(abi::START), SUCCESS, format_args!("START"));
                check(event.wait(LONG_MS), format_args!("no event"));
            }
            drop_in(&order, alloc::vec![Some(Box::new(s)), Some(Box::new(Section(opened.section))), Some(Box::new(view)), Some(Box::new(event))]);
        }
    }
}

/// The card's handle, its section and view, stopped and running.
pub fn renders() {
    for running in [false, true] {
        for order in permutations(3) {
            let r = Device::open(abi::RENDER);
            let all: abi::Outputs = r.get(abi::OUTPUTS, &[]);
            let null = all.outputs[..all.count as usize].iter().find(|o| o.kind == abi::KIND_NULL).map_or(0, |o| o.id);
            let how = abi::OpenOutput { output: null, rate: abi::RATE, bits: abi::BITS_16, period: abi::PERIOD, periods: 2, reserved: 0 };
            let opened: abi::OpenedOutput = r.get(abi::OPEN, how.as_bytes());
            let view = View::new(opened.section);
            if running {
                gives(r.bare(abi::START), SUCCESS, format_args!("START"));
                let now: abi::OutputNow = r.get(abi::WAIT, abi::WaitOutput { periods: 0, serial: all.serial, timeout: LONG_MS }.as_bytes());
                check(now.periods > 0 || now.serial != all.serial, format_args!("no period"));
            }
            drop_in(&order, alloc::vec![Some(Box::new(r)), Some(Box::new(Section(opened.section))), Some(Box::new(view))]);
        }
    }
}
