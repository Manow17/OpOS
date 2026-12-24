use super::Rig;
use crate::Scene;
use crate::particles::*;

#[test]
fn the_gpu_moves_them_as_the_processor_does() {
    let rig = Rig::default();
    let mut scene = Particles::new(&rig.device).unwrap();
    let target = rig.target(64, 40);
    let mut plain = Plain::new(1);
    let mut bounced = 0;
    // One step a picture, then several, then from the start again.
    for n in (1..60).chain([100, 1000, 1001, 7]) {
        rig.draw(&mut scene, &target, n);
        if plain.steps > n {
            plain = Plain::new(1);
        }
        while plain.steps < n {
            plain.step();
            bounced += plain.some.iter().filter(|(_, p)| p[..3].iter().any(|v| v.abs() == 1.0)).count();
        }
        assert!(plain.same(scene.now()), "after {n} steps");
        scene.check().unwrap();
    }
    assert!(bounced > 100, "only {bounced} at the walls");
    assert!(plain.some.iter().all(|(_, p)| p[..3].iter().all(|v| v.abs() <= 1.0)));
}

#[test]
fn a_particle_of_another_place_is_noticed() {
    let mut plain = Plain::new(1);
    plain.step();
    let mut all: std::vec::Vec<Particle> = plain.some.iter().map(|s| s.1).collect();
    assert!(plain.same(&all));
    all[77][5] = f32::from_bits(all[77][5].to_bits() ^ 1);
    assert!(!plain.same(&all));
}

/// A pixel glows exactly where a particle covers its middle.
#[test]
fn they_are_drawn_where_they_are() {
    let rig = Rig::default();
    let mut scene = Particles::new(&rig.device).unwrap();
    let (w, h) = (480u32, 300u32);
    let picture = rig.draw(&mut scene, &rig.target(w, h), 40);
    picture.keep("particles.ppm");
    let eye = eye(40, w, h);
    // Covered for sure, and perhaps (a side within a 100th of the middle).
    let mut lit = std::vec![0u8; (w * h) as usize];
    for p in scene.now() {
        let at: [f32; 4] = core::array::from_fn(|r| eye[r][0] * p[0] + eye[r][1] * p[1] + eye[r][2] * p[2] + eye[r][3]);
        let (x, y) = ((at[0] / at[3] * 0.5 + 0.5) * w as f32, (0.5 - at[1] / at[3] * 0.5) * h as f32);
        for (py, px) in (y as i32 - 3..y as i32 + 4).flat_map(|py| (x as i32 - 3..x as i32 + 4).map(move |px| (py, px))) {
            if (0..w as i32).contains(&px) && (0..h as i32).contains(&py) {
                let far = (px as f32 + 0.5 - x).abs().max((py as f32 + 0.5 - y).abs()) - SIDE / 2.0;
                let how = if far < -0.01 { 2 } else { u8::from(far < 0.01) };
                let l = &mut lit[(py as u32 * w + px as u32) as usize];
                *l = how.max(*l);
            }
        }
    }
    let night = NIGHT.map(|v| (v * 255.0).round() as u8);
    for (i, (&lit, &is)) in lit.iter().zip(&picture.pixels).enumerate() {
        let glows = is != night[..3];
        assert!(lit == 1 || glows == (lit == 2), "({}, {}) is {is:?}", i as u32 % w, i as u32 / w);
    }
    let share = lit.iter().filter(|l| **l == 2).count() * 100 / lit.len();
    assert!((10..90).contains(&share), "{share} % of the pixels glow");
}
