//! Where the pictures of windows inside others go (PLACES).

use super::super::gpu::rig::failed;
use super::rig::{Compositor, Stage, Window, leaves_nothing};
use super::{TestResult, check};
use crate::gpu::{abi, chain};
use crate::gui::wm::{Rect, WM, WS_VISIBLE};
use crate::ntstatus as nt;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::plain::Plain;

/// What PLACES says, asked with room for `room` bytes.
fn ask(room: usize) -> Result<Vec<(abi::Place, Vec<[i32; 4]>)>, nt::NtStatus> {
    let mut out = vec![0u8; room];
    let n = chain::places(&mut out)?;
    fn next<T: Plain>(from: &mut &[u8]) -> T {
        let (one, rest) = from.split_at(size_of::<T>());
        *from = rest;
        T::from_bytes(one).unwrap()
    }
    let from = &mut &out[..n];
    let head: abi::Places = next(from);
    let places: Vec<abi::Place> = (0..head.count).map(|_| next(from)).collect();
    let all: Vec<_> = places.into_iter().map(|p| (p, (0..p.count).map(|_| next(from)).collect::<Vec<_>>())).collect();
    assert!(from.is_empty() && all.iter().map(|(_, r)| r.len()).sum::<usize>() == head.rects as usize);
    Ok(all)
}

/// Puts a window at a place, its client area being all of it.
fn put(w: &Window, r: Rect, after: Option<u64>) -> TestResult {
    let mut m = WM.lock();
    m.set_pos(w.handle, Some(r), Some(r), after).map_err(failed("a window's place"))?;
    m.sync(w.handle as u32);
    Ok(())
}

fn show(w: &Window, on: bool) {
    let mut m = WM.lock();
    if let Some(w) = m.get_mut(w.handle) {
        w.style = if on { w.style | WS_VISIBLE } else { w.style & !WS_VISIBLE };
    }
    m.sync(w.handle as u32);
}

/// Whether exactly the pixels for which `seen` says so are in `rects`, and
/// none twice; in the 100 by 100 from the top-level window's corner.
fn same(rects: &[[i32; 4]], seen: impl Fn(i32, i32) -> bool, what: &str) -> TestResult {
    for y in 0..100 {
        for x in 0..100 {
            let n = rects.iter().filter(|r| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y)).count();
            check!(n == usize::from(seen(x, y)), "{what}: ({x}, {y}) is in {n} of {rects:?}");
        }
    }
    Ok(())
}

fn inside([l, t, r, b]: Rect) -> impl Fn(i32, i32) -> bool {
    move |x, y| (l..r).contains(&x) && (t..b).contains(&y)
}

pub fn of_children() -> TestResult {
    leaves_nothing(|| {
        let (stage, compositor) = (Stage::new()?, Compositor::new()?);
        let top = stage.window()?;
        put(&top, [300, 200, 400, 300], None)?;
        // Pictures of top-level windows are the scene's.
        let over_top = stage.chain(&top)?;
        over_top.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        check!(ask(4096).map_err(failed("PLACES"))?.is_empty());
        let child = stage.window_in(top.handle)?;
        put(&child, [310, 220, 374, 268], None)?;
        let c = stage.chain(&child)?;
        check!(ask(4096).map_err(failed("PLACES"))?.is_empty(), "a chain that never presented shows");
        c.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        let one = || -> Result<(abi::Place, Vec<[i32; 4]>), String> {
            let mut all = ask(4096).map_err(failed("PLACES"))?;
            check!(all.len() == 1, "{} windows, not one", all.len());
            Ok(all.remove(0))
        };
        let (p, rects) = one()?;
        check!((p.window, p.root, p.chain, p.client) == (child.handle, top.handle, c.chain, [10, 20, 74, 68]));
        check!(rects == [p.client], "all of it is seen: {rects:?}");
        // The window it is in moves: nothing changes. It moves in there: cut
        // at the edge.
        put(&top, [500, 100, 600, 200], None)?;
        check!(one()?.1 == rects);
        put(&child, [550, 170, 614, 218], None)?;
        let (p, rects) = one()?;
        check!((p.client, &rects[..]) == ([50, 70, 114, 118], &[[50, 70, 100, 100]][..]), "{:?} {rects:?}", p.client);
        put(&child, [510, 120, 574, 168], None)?;
        // A sibling above it, then below it.
        let sibling = stage.window_in(top.handle)?;
        put(&sibling, [540, 110, 560, 150], Some(0))?;
        let (own, other) = (inside([10, 20, 74, 68]), inside([40, 10, 60, 50]));
        same(&one()?.1, |x, y| own(x, y) && !other(x, y), "a sibling above")?;
        put(&sibling, [540, 110, 560, 150], Some(child.handle))?;
        same(&one()?.1, &own, "a sibling below")?;
        put(&sibling, [540, 110, 560, 150], Some(0))?;
        // Its own child, which has none.
        let within = stage.window_in(child.handle)?;
        put(&within, [512, 122, 520, 130], None)?;
        let small = inside([12, 22, 20, 30]);
        same(&one()?.1, |x, y| own(x, y) && !other(x, y) && !small(x, y), "a sibling and a child")?;
        // One deeper in, which the sibling of the window around it covers too.
        put(&within, [530, 130, 594, 178], None)?;
        let deep = stage.chain(&within)?;
        deep.present(1, 0, (0, 0)).map_err(failed("PRESENT"))?;
        let all = ask(4096).map_err(failed("PLACES"))?;
        let (_, rects) = all.iter().find(|(p, _)| p.window == within.handle).ok_or("the window inside the window inside is not there")?;
        let deeper = inside([30, 30, 74, 68]);
        same(rects, |x, y| deeper(x, y) && !other(x, y), "a window inside a window inside")?;
        // Less room than it takes.
        let need = size_of::<abi::Places>() + all.iter().map(|(_, r)| size_of::<abi::Place>() + 16 * r.len()).sum::<usize>();
        check!(ask(need).is_ok());
        for room in [0, 1, 7, 8, need - 1] {
            check!(ask(room).err() == Some(nt::BUFFER_TOO_SMALL), "{room} bytes were enough");
        }
        // Hidden ones, themselves or with what is around them, are not told.
        show(&child, false);
        check!(ask(4096).map_err(failed("PLACES"))?.is_empty());
        show(&child, true);
        show(&top, false);
        check!(ask(4096).map_err(failed("PLACES"))?.is_empty());
        show(&top, true);
        check!(ask(4096).map_err(failed("PLACES"))?.len() == 2);
        drop(sibling);
        same(&ask(4096).map_err(failed("PLACES"))?.iter().find(|(p, _)| p.window == child.handle).ok_or("the child is gone")?.1, |x, y| own(x, y) && !deeper(x, y), "the sibling went")?;
        // Hundreds of windows cut to pieces do not take a whole one's place.
        let cut = |n: usize| (abi::Place { count: n as u32, ..abi::Place::zeroed() }, vec![[0, 0, 1, 1]; n]);
        let mut many: Vec<_> = (0..400).map(|i| cut(if i % 4 == 0 { 1 } else { 256 })).collect();
        chain::thin_out(&mut many);
        let left = many.iter().map(|(_, r)| r.len()).sum::<usize>();
        check!((8_192..=16_384).contains(&left), "{left} rectangles are left of 76900");
        check!(many.iter().enumerate().all(|(i, (p, r))| p.count as usize == r.len() && (i % 4 != 0 || r.len() == 1)));
        // Only the display's owner hears of it.
        let mut out = [0u8; 8];
        check!(stage.program.ioctl(stage.device, abi::PLACES, &[], &mut out).err() == Some(nt::ACCESS_DENIED));
        check!(compositor.0.program.ioctl(compositor.0.device, abi::PLACES, &[0], &mut out).err() == Some(nt::INFO_LENGTH_MISMATCH));
        Ok(())
    })
}
