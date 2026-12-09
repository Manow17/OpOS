//! Snap tiling: where a window goes when it is dragged to an edge or a
//! corner of the screen, or moved with Win and an arrow key.
//!
//! user32's move loop (DefWindowProc's SC_MOVE, in every program) asks
//! [`at`] where the cursor is while a window is dragged, shows the
//! compositor where the window would go and puts it there when the button
//! goes up; the desktop shell turns Win+arrow keys into a WM_SYSCOMMAND
//! (`SC_SNAP`, the arrow in lParam) that the window's own DefWindowProc
//! answers with [`key`]. Both place the window with [`rect`] in the work
//! area, so a drag and a key give the same rectangles.
//!
//! The rectangles are what is seen of the window (its frame's border
//! included, its invisible sizing area not): the halves and quarters of
//! the work area, as Windows 11 snaps them. [`window_rect`] adds the
//! invisible sizing area back.

/// Where a snapped window is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What a drag would do if the button went up where the cursor is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Snap(Zone),
    Maximize,
}

/// A window's state as the keys see it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Normal,
    Maximized,
    Snapped(Zone),
}

/// What a Win+arrow key does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    Snap(Zone),
    Maximize,
    /// Back to the size and place it had before it was snapped or
    /// maximized.
    Restore,
    Minimize,
}

/// The cursor is on an edge when it is this close to it (the cursor
/// stops at the screen's last pixel).
pub const EDGE: i32 = 2;
/// Along a side edge, this close to the work area's top or bottom is a
/// corner (a quarter); along the top edge, this close to a side.
pub const CORNER: i32 = 80;

/// WM_SYSCOMMAND code of a snap asked for by the shell (Win+arrow): the
/// arrow's virtual key in lParam. OpOS's own (DefWindowProc answers it;
/// Windows has no such code).
pub const SC_SNAP: usize = 0xF1E0;

pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;

/// The visible rectangle of a window snapped to `zone` of work area
/// `work` (`[left, top, right, bottom)`, screen coordinates).
pub const fn rect(zone: Zone, work: [i32; 4]) -> [i32; 4] {
    let [l, t, r, b] = work;
    let mx = l + (r - l) / 2;
    let my = t + (b - t) / 2;
    match zone {
        Zone::Left => [l, t, mx, b],
        Zone::Right => [mx, t, r, b],
        Zone::TopLeft => [l, t, mx, my],
        Zone::TopRight => [mx, t, r, my],
        Zone::BottomLeft => [l, my, mx, b],
        Zone::BottomRight => [mx, my, r, b],
    }
}

/// The window rectangle whose visible part is `visible`, for a frame with
/// `invisible` pixels of invisible sizing area (`frame::invisible`: on the
/// left, right and bottom).
pub const fn window_rect(visible: [i32; 4], invisible: i32) -> [i32; 4] {
    [visible[0] - invisible, visible[1], visible[2] + invisible, visible[3] + invisible]
}

/// What a drag would do with the cursor at (x, y) on a screen of
/// `screen` (width, height) with work area `work`: the side edges snap
/// to halves, or to quarters near the work area's top and bottom; the top
/// edge maximizes, or snaps to the top quarters near the sides.
pub const fn at(x: i32, y: i32, screen: (i32, i32), work: [i32; 4]) -> Option<Target> {
    let left = x < EDGE;
    let right = x >= screen.0 - EDGE;
    let top = y < EDGE;
    if left || right {
        if y < work[1] + CORNER {
            return Some(Target::Snap(if left { Zone::TopLeft } else { Zone::TopRight }));
        }
        if y >= work[3] - CORNER {
            return Some(Target::Snap(if left { Zone::BottomLeft } else { Zone::BottomRight }));
        }
        return Some(Target::Snap(if left { Zone::Left } else { Zone::Right }));
    }
    if top {
        if x < work[0] + CORNER {
            return Some(Target::Snap(Zone::TopLeft));
        }
        if x >= work[2] - CORNER {
            return Some(Target::Snap(Zone::TopRight));
        }
        return Some(Target::Maximize);
    }
    None
}

/// What Win and arrow key `vk` does to a window in `state`: from a normal
/// window, Left and Right snap to the halves, Up maximizes and Down
/// minimizes; from a maximized one, Left and Right snap, Down restores.
/// A half goes up and down to its quarters, and back to its normal place
/// with the opposite arrow; a quarter goes across to the other quarter of
/// its row, up or down to its half, and on to maximized (Up from a top
/// quarter) or minimized (Down from a bottom one).
pub const fn key(state: State, vk: u32) -> Action {
    use Zone::*;
    match (state, vk) {
        (State::Normal, VK_LEFT) | (State::Maximized, VK_LEFT) => Action::Snap(Left),
        (State::Normal, VK_RIGHT) | (State::Maximized, VK_RIGHT) => Action::Snap(Right),
        (State::Normal, VK_UP) => Action::Maximize,
        (State::Normal, VK_DOWN) => Action::Minimize,
        (State::Maximized, VK_DOWN) => Action::Restore,
        (State::Snapped(Left), VK_RIGHT) | (State::Snapped(Right), VK_LEFT) => Action::Restore,
        (State::Snapped(Left), VK_UP) => Action::Snap(TopLeft),
        (State::Snapped(Left), VK_DOWN) => Action::Snap(BottomLeft),
        (State::Snapped(Right), VK_UP) => Action::Snap(TopRight),
        (State::Snapped(Right), VK_DOWN) => Action::Snap(BottomRight),
        (State::Snapped(TopLeft), VK_RIGHT) => Action::Snap(TopRight),
        (State::Snapped(TopRight), VK_LEFT) => Action::Snap(TopLeft),
        (State::Snapped(BottomLeft), VK_RIGHT) => Action::Snap(BottomRight),
        (State::Snapped(BottomRight), VK_LEFT) => Action::Snap(BottomLeft),
        (State::Snapped(TopLeft), VK_DOWN) => Action::Snap(Left),
        (State::Snapped(TopRight), VK_DOWN) => Action::Snap(Right),
        (State::Snapped(BottomLeft), VK_UP) => Action::Snap(Left),
        (State::Snapped(BottomRight), VK_UP) => Action::Snap(Right),
        (State::Snapped(TopLeft), VK_UP) | (State::Snapped(TopRight), VK_UP) => Action::Maximize,
        (State::Snapped(BottomLeft), VK_DOWN) | (State::Snapped(BottomRight), VK_DOWN) => Action::Minimize,
        _ => Action::None,
    }
}

/// Where a window `w` wide whose caption was grabbed at (gx, gy) of its
/// rectangle `from` (screen) goes when a drag pulls it out of a maximized
/// or snapped state back to its normal width `nw`: under the cursor at
/// (x, y), at the same fraction of its width as before (so a grab near the
/// right end stays near it) and as far below the cursor as before. Returns
/// the new rectangle's left and top.
pub const fn unsnap_origin(from: [i32; 4], grab: (i32, i32), cursor: (i32, i32), nw: i32) -> (i32, i32) {
    let w = from[2] - from[0];
    let fx = grab.0 - from[0];
    let off = if w > 0 { (fx as i64 * nw as i64 / w as i64) as i32 } else { nw / 2 };
    (cursor.0 - off, cursor.1 - (grab.1 - from[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (1280, 800);
    const WORK: [i32; 4] = [0, 0, 1280, 728];

    #[test]
    fn halves_and_quarters_tile_the_work_area() {
        // The two halves and the four quarters cover the work area
        // without overlapping.
        for set in [&[Zone::Left, Zone::Right][..], &[Zone::TopLeft, Zone::TopRight, Zone::BottomLeft, Zone::BottomRight][..]] {
            let mut area = 0i64;
            for &z in set {
                let r = rect(z, WORK);
                assert!(r[0] >= WORK[0] && r[1] >= WORK[1] && r[2] <= WORK[2] && r[3] <= WORK[3], "{z:?} {r:?}");
                area += i64::from(r[2] - r[0]) * i64::from(r[3] - r[1]);
                for &o in set {
                    if o != z {
                        let q = rect(o, WORK);
                        let overlap = r[0] < q[2] && q[0] < r[2] && r[1] < q[3] && q[1] < r[3];
                        assert!(!overlap, "{z:?} overlaps {o:?}");
                    }
                }
            }
            assert_eq!(area, i64::from(WORK[2] - WORK[0]) * i64::from(WORK[3] - WORK[1]));
        }
        // An odd work area splits without a gap.
        let odd = [3, 5, 1001, 707];
        assert_eq!(rect(Zone::Left, odd)[2], rect(Zone::Right, odd)[0]);
        assert_eq!(rect(Zone::TopLeft, odd)[3], rect(Zone::BottomLeft, odd)[1]);
    }

    #[test]
    fn edges_and_corners() {
        assert_eq!(at(0, 400, SCREEN, WORK), Some(Target::Snap(Zone::Left)));
        assert_eq!(at(1279, 400, SCREEN, WORK), Some(Target::Snap(Zone::Right)));
        assert_eq!(at(640, 0, SCREEN, WORK), Some(Target::Maximize));
        assert_eq!(at(0, 0, SCREEN, WORK), Some(Target::Snap(Zone::TopLeft)));
        assert_eq!(at(1279, 0, SCREEN, WORK), Some(Target::Snap(Zone::TopRight)));
        assert_eq!(at(0, 79, SCREEN, WORK), Some(Target::Snap(Zone::TopLeft)));
        assert_eq!(at(0, 80, SCREEN, WORK), Some(Target::Snap(Zone::Left)));
        assert_eq!(at(79, 0, SCREEN, WORK), Some(Target::Snap(Zone::TopLeft)));
        assert_eq!(at(80, 0, SCREEN, WORK), Some(Target::Maximize));
        assert_eq!(at(1200, 0, SCREEN, WORK), Some(Target::Snap(Zone::TopRight)));
        // Near the work area's bottom (above the dock), and below it.
        assert_eq!(at(0, 648, SCREEN, WORK), Some(Target::Snap(Zone::BottomLeft)));
        assert_eq!(at(1279, 799, SCREEN, WORK), Some(Target::Snap(Zone::BottomRight)));
        assert_eq!(at(2, 400, SCREEN, WORK), None);
        assert_eq!(at(640, 2, SCREEN, WORK), None);
        assert_eq!(at(640, 799, SCREEN, WORK), None);
    }

    #[test]
    fn keys_walk_the_states() {
        use State::*;
        let mut s = Normal;
        let mut walk = |vk: u32| {
            let a = key(s, vk);
            s = match a {
                Action::Snap(z) => Snapped(z),
                Action::Maximize => Maximized,
                Action::Restore => Normal,
                Action::Minimize | Action::None => s,
            };
            a
        };
        assert_eq!(walk(VK_LEFT), Action::Snap(Zone::Left));
        assert_eq!(walk(VK_UP), Action::Snap(Zone::TopLeft));
        assert_eq!(walk(VK_RIGHT), Action::Snap(Zone::TopRight));
        assert_eq!(walk(VK_DOWN), Action::Snap(Zone::Right));
        assert_eq!(walk(VK_DOWN), Action::Snap(Zone::BottomRight));
        assert_eq!(walk(VK_RIGHT), Action::None);
        assert_eq!(walk(VK_UP), Action::Snap(Zone::Right));
        assert_eq!(walk(VK_LEFT), Action::Restore);
        assert_eq!(walk(VK_UP), Action::Maximize);
        assert_eq!(walk(VK_UP), Action::None);
        assert_eq!(walk(VK_RIGHT), Action::Snap(Zone::Right));
        assert_eq!(key(Maximized, VK_DOWN), Action::Restore);
        assert_eq!(key(Normal, VK_DOWN), Action::Minimize);
        assert_eq!(key(Snapped(Zone::BottomLeft), VK_DOWN), Action::Minimize);
        assert_eq!(key(Snapped(Zone::TopRight), VK_UP), Action::Maximize);
        assert_eq!(key(Normal, 0x41), Action::None);
    }

    #[test]
    fn unsnapping_keeps_the_grab() {
        // Grabbed at 3/4 of a 640-wide half: 3/4 of 400 left of the cursor.
        let (x, y) = unsnap_origin([0, 0, 640, 728], (480, 12), (500, 30), 400);
        assert_eq!((x, y), (500 - 300, 30 - 12));
        assert_eq!(window_rect([0, 0, 640, 728], 7), [-7, 0, 647, 735]);
    }
}
