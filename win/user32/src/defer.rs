//! BeginDeferWindowPos, DeferWindowPos and EndDeferWindowPos: several
//! windows moved together, in the order given.

use crate::sys::*;
use crate::window;
use alloc::vec::Vec;

const ERROR_INVALID_DWP_HANDLE: u32 = 1405;

struct Move {
    hwnd: usize,
    after: usize,
    place: [i32; 4],
    flags: u32,
}

static BATCHES: Lock<(Vec<(usize, Vec<Move>)>, usize)> = Lock::new((Vec::new(), 0));
const HANDLES: usize = 0x1100_0000;

#[unsafe(no_mangle)]
pub extern "system" fn BeginDeferWindowPos(count: i32) -> usize {
    if count < 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    BATCHES.with(|(b, last)| {
        *last += 4;
        b.push((HANDLES + *last, Vec::new()));
        HANDLES + *last
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn DeferWindowPos(batch: usize, hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> usize {
    if query(hwnd).is_none() {
        return 0;
    }
    let kept = BATCHES.with(|(b, _)| b.iter_mut().find(|b| b.0 == batch).map(|b| b.1.push(Move { hwnd, after, place: [x, y, cx, cy], flags })).is_some());
    if !kept {
        set_error(ERROR_INVALID_DWP_HANDLE);
        return 0;
    }
    batch
}

#[unsafe(no_mangle)]
pub extern "system" fn EndDeferWindowPos(batch: usize) -> i32 {
    let Some(moves) = BATCHES.with(|(b, _)| b.iter().position(|b| b.0 == batch).map(|i| b.remove(i).1)) else {
        set_error(ERROR_INVALID_DWP_HANDLE);
        return 0;
    };
    for m in moves {
        let [x, y, cx, cy] = m.place;
        window::SetWindowPos(m.hwnd, m.after, x, y, cx, cy, m.flags);
    }
    1
}
