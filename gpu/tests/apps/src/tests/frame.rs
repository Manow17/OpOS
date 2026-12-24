use super::Rig;
use crate::frame::*;

/// What a pixel shows; None on a seam of the walls, where either is right.
fn plain(n: u64, w: u32, h: u32, x: u32, y: u32) -> Option<[u8; 3]> {
    let bar = bar(n, w);
    // The walls' sides, in quarters of a pixel, against the pixel's middle.
    let (px, py) = (4 * x + 2, 4 * y + 2);
    if px >= w && px < 3 * w && py >= h && py < 3 * h {
        return match px.cmp(&(2 * w)) {
            std::cmp::Ordering::Less => Some(WALLS[0]),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(WALLS[1]),
        };
    }
    Some(if x < EDGE || y < EDGE || x + EDGE >= w || y + EDGE >= h {
        BORDER
    } else if (bar..bar + BAR).contains(&x) {
        BRIGHT
    } else if x % LINES == 0 || y % LINES == 0 {
        LINE
    } else {
        GROUND
    })
}

#[test]
fn every_pixel_is_right_in_every_size() {
    let rig = Rig::default();
    // One scene for all of them: its depth has to follow.
    let mut scene = Frame::new(&rig.device).unwrap();
    for (n, (w, h)) in (0..).zip([(480, 300), (1, 1), (7, 200), (333, 41), (64, 64), (1279, 801), (480, 300)]) {
        let n = n * 17;
        let picture = rig.draw(&mut scene, &rig.target(w, h), n);
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            if let Some(want) = plain(n, w, h, x, y) {
                assert_eq!(picture.at(x, y), want, "({x}, {y}) of {w}x{h}");
            }
        }
        picture.keep(&std::format!("frame-{w}x{h}.ppm"));
    }
}
