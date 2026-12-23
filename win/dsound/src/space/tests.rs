use super::*;

/// xorshift64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// `lo` to `hi`.
    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u32 << 24) as f32)
    }

    fn vector(&mut self, size: f32) -> Vector {
        Vector::new(self.between(-size, size), self.between(-size, size), self.between(-size, size))
    }

    /// Any float: often a special one, else random bits.
    fn hostile(&mut self) -> f32 {
        const SPECIAL: [f32; 12] =
            [0.0, -0.0, 1.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN, f32::MIN_POSITIVE, 1e-45, -1e-45];
        let r = self.next() >> 20;
        if r & 3 == 0 { SPECIAL[(r >> 2) as usize % SPECIAL.len()] } else { f32::from_bits((r >> 2) as u32) }
    }

    fn hostile_vector(&mut self) -> Vector {
        Vector::new(self.hostile(), self.hostile(), self.hostile())
    }
}

fn near(a: f64, b: f64, within: f64) {
    assert!((a - b).abs() <= within, "{a} is not {b}");
}

fn at(x: f32, y: f32, z: f32) -> Buffer {
    Buffer { position: Vector::new(x, y, z), ..Buffer::default() }
}

fn power(p: Placed) -> f64 {
    p.gains.iter().map(|&g| f64::from(g) * f64::from(g)).sum()
}

fn volume(p: Placed) -> f64 {
    power(p).sqrt()
}

fn heard(b: &Buffer) -> Placed {
    place(&Listener::default(), b, false)
}

fn bits(v: Vector) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn from_bits(b: [u32; 3]) -> Vector {
    Vector::new(f32::from_bits(b[0]), f32::from_bits(b[1]), f32::from_bits(b[2]))
}

/// A vector turned about the y axis (from z towards x).
fn turned(v: Vector, angle: f64) -> Vector {
    let (s, c) = (angle.sin(), angle.cos());
    let (x, z) = (f64::from(v.x), f64::from(v.z));
    Vector::new((x * c + z * s) as f32, v.y, (z * c - x * s) as f32)
}

#[test]
fn defaults_are_windows_s() {
    let b = Buffer::default();
    assert_eq!((b.size, b.inside_angle, b.outside_angle, b.outside_volume, b.min, b.max, b.mode), (64, 360, 360, 0, 1.0, 1e9, NORMAL));
    assert_eq!((b.position, b.velocity, b.cone), (Vector::default(), Vector::default(), Vector::new(0.0, 0.0, 1.0)));
    let l = Listener::default();
    assert_eq!((l.size, l.distance, l.rolloff, l.doppler), (64, 1.0, 1.0, 1.0));
    assert_eq!((l.front, l.top), (Vector::new(0.0, 0.0, 1.0), Vector::new(0.0, 1.0, 0.0)));
}

/// Front and top as set and as Windows gave them back.
#[test]
fn orientations_to_the_last_bit() {
    const ROWS: [[[u32; 3]; 4]; 9] = [
        [
            [0x3F800000, 0x40000000, 0x40400000],
            [0x40800000, 0x40A00000, 0x40C00000],
            [0x3E88D677, 0x3F08D677, 0x3F4D41B2],
            [0x3F5F7483, 0x3E5F747E, 0xBEDF7482],
        ],
        [[0, 0, 0x3F800000], [0, 0x3F800000, 0], [0, 0, 0x3F800000], [0, 0x3F800000, 0x80000000]],
        [[0, 0, 0xBF800000], [0, 0x3F800000, 0], [0, 0, 0xBF800000], [0, 0x3F800000, 0]],
        [
            [0xC4338560, 0xC42A4F4C, 0x4422D937],
            [0x444DAEA8, 0xC35EB53F, 0x437DB852],
            [0xBF1B23EB, 0xBF132E17, 0x3F0CBB6A],
            [0x3F4B8409, 0xBED3FC52, 0x3EE30160],
        ],
        [
            [0xBE1E8C1F, 0x3E27F699, 0xBA821349],
            [0xC0436D0D, 0xC081DE71, 0xC028856D],
            [0xBF2FB96E, 0x3F3A290E, 0xBB902AEC],
            [0xBF2459ED, 0xBF1BDC10, 0xBEEE9983],
        ],
        [
            [0xC1E74D26, 0x4272BFB8, 0xC2C7287D],
            [0x3B476AD4, 0x41A39338, 0xBC016351],
            [0xBE766C59, 0x3F014F41, 0xBF542DB8],
            [0x3E10824B, 0x3F5CF0F4, 0x3EF8521B],
        ],
        [
            [0xCB12E1AF, 0x3D4FFB8E, 0xA349BD63],
            [0xB7C387DF, 0x81DCFC8A, 0xCE8D59C0],
            [0xBF800000, 0x31B53F1D, 0x97AFCE64],
            [0x17AFCE5E, 0x9AFAB80D, 0xBF800000],
        ],
        [
            [0x19D5F71C, 0x1DC3FCE8, 0x04187855],
            [0xFD970F61, 0x610A0E9B, 0xEFD6CC3F],
            [0x3B8BBD61, 0x3F7FFF67, 0x25C727AF],
            [0xBF7FFF68, 0x3B8BBD61, 0xB1B60270],
        ],
        // 1 2 3 and -7 -14 -21, parallel but for the rounding
        [
            [0x3F800000, 0x40000000, 0x40400000],
            [0xC0E00000, 0xC1600000, 0xC1A80000],
            [0x3E88D677, 0x3F08D677, 0x3F4D41B2],
            [0x3EB7964C, 0x3F37964C, 0xBF18FD40],
        ],
    ];
    for [front, top, f, t] in ROWS {
        let mut l = Listener::default();
        assert_eq!(l.set_orientation(from_bits(front), from_bits(top)), OK);
        assert_eq!((bits(l.front), bits(l.top)), (f, t), "{front:x?} {top:x?}");
        let mut b = Buffer::default();
        assert_eq!(b.set_cone(from_bits(front)), OK);
        assert_eq!(bits(b.cone), f);
    }
}

#[test]
fn orientations_refused() {
    let v = Vector::new;
    let mut l = Listener::default();
    for (front, top) in [
        (v(0.0, 0.0, 0.0), v(0.0, 1.0, 0.0)),
        (v(0.0, 0.0, 1.0), v(0.0, 0.0, 0.0)),
        (v(0.0, 0.0, 1.0), v(0.0, 0.0, -3.0)),
        (v(1.0, 2.0, 3.0), v(2.0, 4.0, 6.0)),
        (v(5.0, 7.0, 11.0), v(55.0, 77.0, 121.0)),
        (v(f32::NAN, 0.0, 1.0), v(0.0, 1.0, 0.0)),
        (v(0.0, 0.0, 1.0), v(0.0, f32::NAN, 0.0)),
    ] {
        assert_eq!(l.set_orientation(front, top), INVALID, "{front:?} {top:?}");
        assert_eq!(l, Listener::default());
    }
}

#[test]
fn long_vectors() {
    let mut b = Buffer::default();
    assert_eq!(b.set_position(Vector::new(3e38, 3e38, 3e38)), OK);
    assert_eq!(bits(b.position), [0x7F1252DB; 3]);
    assert_eq!(b.set_cone(Vector::new(3e38, 3e38, 3e38)), OK);
    assert_eq!(bits(b.cone), [0x3F13CD39; 3]);
    b.set_position(Vector::new(f32::MAX, 2.0, 3.0));
    assert_eq!(b.position, Vector::new(f32::MAX, 2.0, 3.0));
    b.set_velocity(Vector::new(1.0, f32::NEG_INFINITY, 3.0));
    assert!(b.velocity.x == 0.0 && b.velocity.y.is_nan() && b.velocity.z == 0.0);
    b.set_velocity(Vector::new(1.0, 2.0, f32::NAN));
    assert!(b.velocity.x == 1.0 && b.velocity.y == 2.0 && b.velocity.z.is_nan());
}

#[test]
fn numbers_accepted_and_refused() {
    const VALUES: [f32; 11] = [0.0, -0.0, 1e-45, f32::MIN_POSITIVE, 1.0, -1.0, 10.0, 10.000001, f32::MAX, f32::INFINITY, f32::NAN];
    type Set = fn(f32) -> i32;
    let distance: Set = |f| Buffer::default().set_min(f);
    let greatest: Set = |f| Buffer::default().set_max(f);
    let metres: Set = |f| Listener::default().set_distance(f);
    let rolloff: Set = |f| Listener::default().set_rolloff(f);
    let doppler: Set = |f| Listener::default().set_doppler(f);
    for (set, taken) in
        [(distance, "..xxx.xxxx."), (greatest, "..xxx.xxxx."), (metres, "...xx.xxx.x"), (rolloff, "xxxxx.x...x"), (doppler, "xxxxx.x...x")]
    {
        for (value, taken) in VALUES.into_iter().zip(taken.chars()) {
            assert_eq!(set(value), if taken == 'x' { OK } else { INVALID }, "{value}");
        }
    }
    let mut b = Buffer::default();
    for (inside, outside, r) in [(0, 0, OK), (0, 360, OK), (20, 10, INVALID), (0, 361, INVALID), (u32::MAX, u32::MAX, INVALID), (90, 90, OK)] {
        assert_eq!(b.set_angles(inside, outside), r);
    }
    assert_eq!((b.inside_angle, b.outside_angle), (90, 90));
    for (volume, r) in [(0, OK), (1, INVALID), (-10001, INVALID), (i32::MIN, INVALID), (-10000, OK)] {
        assert_eq!(b.set_outside_volume(volume), r);
    }
    assert_eq!(b.outside_volume, -10000);
    for (mode, r) in [(0, OK), (1, OK), (2, OK), (3, INVALID), (u32::MAX, INVALID)] {
        assert_eq!(b.set_mode(mode), r);
    }
    assert_eq!(b.mode, DISABLE);
}

#[test]
fn all_parameters() {
    let good = Buffer { position: Vector::new(1.0, 2.0, 3.0), cone: Vector::new(1.0, 2.0, 3.0), min: 60.0, max: 50.0, mode: 1, ..Buffer::default() };
    let mut b = Buffer::default();
    let mut all = good;
    assert_eq!(b.set_all(&mut all), OK);
    assert_eq!(bits(b.cone), [0x3E88D677, 0x3F08D677, 0x3F4D41B2]);
    assert_eq!(all, b);
    for bad in [
        Buffer { size: 60, ..good },
        Buffer { inside_angle: 361, ..good },
        Buffer { cone: Vector::default(), ..good },
        Buffer { outside_volume: 1, ..good },
        Buffer { min: 0.0, ..good },
        Buffer { max: -1.0, ..good },
        Buffer { mode: 3, ..good },
    ] {
        let (mut b, mut all) = (Buffer::default(), bad);
        assert_eq!(b.set_all(&mut all), INVALID);
        assert_eq!((b, all), (Buffer::default(), bad));
    }

    let good = Listener { front: Vector::new(1.0, 2.0, 3.0), top: Vector::new(4.0, 5.0, 6.0), distance: 2.0, ..Listener::default() };
    let mut l = Listener::default();
    let mut all = good;
    assert_eq!(l.set_all(&mut all), OK);
    assert_eq!(bits(l.top), [0x3F5F7483, 0x3E5F747E, 0xBEDF7482]);
    assert_eq!(all, l);
    for bad in [
        Listener { size: 68, ..good },
        Listener { top: good.front, ..good },
        Listener { distance: 0.0, ..good },
        Listener { rolloff: 11.0, ..good },
        Listener { doppler: -1.0, ..good },
    ] {
        let (mut l, mut all) = (Listener::default(), bad);
        assert_eq!(l.set_all(&mut all), INVALID);
        assert_eq!((l, all), (Listener::default(), bad));
    }
}

#[test]
fn deferred_settings() {
    let v = |x| Vector::new(x, 0.0, 0.0);
    let mut b = Deferred::<Buffer>::default();
    assert_eq!(b.set(DEFERRED, Buffer::POSITION, |b| b.set_position(v(7.0))), OK);
    assert_eq!(b.set(DEFERRED, Buffer::MIN, |b| b.set_min(5.0)), OK);
    assert_eq!(b.set(DEFERRED, Buffer::MIN, |b| b.set_min(-5.0)), INVALID);
    assert_eq!(b.set(DEFERRED, Buffer::MODE, |b| b.set_mode(3)), INVALID);
    assert_eq!(b.set(2, Buffer::POSITION, |b| b.set_position(v(8.0))), INVALID);
    assert_eq!(*b.now(), Buffer::default());
    // immediate settings neither apply nor cancel what waits
    assert_eq!(b.set(IMMEDIATE, Buffer::POSITION, |b| b.set_position(v(70.0))), OK);
    assert_eq!(b.set(IMMEDIATE, Buffer::VELOCITY, |b| b.set_velocity(v(4.0))), OK);
    assert_eq!(*b.now(), Buffer { position: v(70.0), velocity: v(4.0), ..Buffer::default() });
    b.commit();
    assert_eq!(*b.now(), Buffer { position: v(7.0), velocity: v(4.0), min: 5.0, ..Buffer::default() });
    b.set(IMMEDIATE, Buffer::POSITION, |b| b.set_position(v(1.0)));
    b.commit();
    assert_eq!(b.now().position, v(1.0));

    // all at once, then one over it
    let mut all = Buffer { position: v(55.0), max: 50.0, mode: 1, outside_angle: 300, inside_angle: 200, outside_volume: -5, ..Buffer::default() };
    b.set(DEFERRED, Buffer::ALL, |b| b.set_all(&mut all));
    b.set(DEFERRED, Buffer::MAX, |b| b.set_max(999.0));
    b.commit();
    assert_eq!(*b.now(), Buffer { max: 999.0, ..all });

    let mut l = Deferred::<Listener>::default();
    let mut all = Listener { position: v(33.0), velocity: v(1.0), front: v(1.0), distance: 2.0, rolloff: 3.0, doppler: 4.0, ..Listener::default() };
    assert_eq!(l.set(DEFERRED, Listener::ALL, |l| l.set_all(&mut all)), OK);
    assert_eq!(*l.now(), Listener::default());
    l.commit();
    assert_eq!(*l.now(), all);
}

#[test]
fn distance_curve() {
    // halved at each doubling
    for (min, d) in [(1.0f32, 2.0f32), (2.0, 4.0), (2.0, 8.0), (10.0, 15.0), (0.5, 1000.0), (3.0, 1e8)] {
        near(volume(heard(&Buffer { min, ..at(0.0, 0.0, d) })), f64::from(min) / f64::from(d), 1e-7);
    }
    // full volume inside
    for d in [0.0, 0.5, 1.0] {
        near(volume(heard(&at(0.0, d, 0.0))), 1.0, 1e-7);
    }
    // the rolloff factor
    for rolloff in [0.0f32, 0.5, 2.0, 10.0] {
        let l = Listener { rolloff, ..Listener::default() };
        near(volume(place(&l, &at(0.0, 0.0, 5.0), false)), 1.0 / (1.0 + f64::from(rolloff) * 4.0), 1e-7);
    }
    // no further decrease, or silence, from the greatest distance on
    let l = Listener::default();
    for (d, quiet, loud) in [(9.0, 1.0 / 9.0, 1.0 / 9.0), (10.0, 0.0, 0.1), (20.0, 0.0, 0.1), (1e30, 0.0, 0.1)] {
        let b = Buffer { max: 10.0, ..at(0.0, 0.0, d) };
        near(volume(place(&l, &b, true)), quiet, 1e-7);
        near(volume(place(&l, &b, false)), loud, 1e-7);
    }
    // a greatest distance below the least
    near(volume(heard(&Buffer { min: 50.0, max: 10.0, ..at(0.0, 0.0, 100.0) })), 1.0, 1e-7);
    // metres in a unit change nothing without movement
    let far = Listener { distance: 1000.0, ..l };
    assert_eq!(place(&far, &at(1.0, 2.0, 3.0), false), heard(&at(1.0, 2.0, 3.0)));
}

#[test]
fn left_and_right() {
    for b in [at(0.0, 0.0, 5.0), at(0.0, 0.0, -5.0), at(0.0, 5.0, 0.0), at(0.0, -5.0, 0.0), at(0.0, 0.0, 0.0), at(0.0, 3.0, -4.0)] {
        let p = heard(&b);
        assert_eq!(p.gains[0], p.gains[1], "{b:?}");
        near(volume(p), if b.position == Vector::default() { 1.0 } else { 0.2 }, 1e-7);
    }
    assert_eq!(heard(&at(1.0, 0.0, 0.0)).gains, [0.0, 1.0]);
    assert_eq!(heard(&at(-1.0, 0.0, 0.0)).gains, [1.0, 0.0]);
    let mut last = -1.0;
    for degree in -90..=90 {
        let (s, c) = f64::from(degree).to_radians().sin_cos();
        let right = heard(&at(s as f32, 0.0, c as f32));
        let left = heard(&at(-s as f32, 0.0, c as f32));
        let behind = heard(&at(s as f32, 0.0, -c as f32));
        assert_eq!(right.gains, [left.gains[1], left.gains[0]]);
        assert_eq!(right.gains, behind.gains);
        near(power(right), 1.0, 1e-6);
        assert!(right.gains[1] > last, "{degree}");
        last = right.gains[1];
    }
}

#[test]
fn where_the_listener_is() {
    let mut r = Random(1);
    for _ in 0..2000 {
        let (p, v, w) = (r.vector(20.0), r.vector(40.0), r.vector(40.0));
        let b = Buffer { position: p, velocity: v, cone: AHEAD, inside_angle: 60, outside_angle: 200, outside_volume: -2000, ..Buffer::default() };
        let l = Listener { velocity: w, ..Listener::default() };
        let still = place(&l, &b, false);
        let same = |l: Listener, b: Buffer| {
            let p = place(&l, &b, false);
            near(p.gains[0].into(), still.gains[0].into(), 2e-4);
            near(p.gains[1].into(), still.gains[1].into(), 2e-4);
            near(p.pitch, still.pitch, 1e-4);
        };
        // both moved
        let m = r.vector(10.0);
        let by = |a: Vector| Vector::new(a.x + m.x, a.y + m.y, a.z + m.z);
        same(Listener { position: by(l.position), ..l }, Buffer { position: by(p), ..b });
        // both turned
        let a = f64::from(r.between(-3.0, 3.0));
        let t = |v| turned(v, a);
        let mut turned_ears = Listener { velocity: t(w), ..l };
        assert_eq!(turned_ears.set_orientation(t(l.front), t(l.top)), OK);
        same(turned_ears, Buffer { position: t(p), velocity: t(v), cone: t(b.cone), ..b });
    }
    // facing back, right is left; upside down as well
    let b = at(3.0, 0.0, 4.0);
    let p = heard(&b).gains;
    let back = Listener { front: Vector::new(0.0, 0.0, -1.0), ..Listener::default() };
    let over = Listener { top: Vector::new(0.0, -1.0, 0.0), ..Listener::default() };
    assert_eq!(place(&back, &b, false).gains, [p[1], p[0]]);
    assert_eq!(place(&over, &b, false).gains, [p[1], p[0]]);
}

#[test]
fn cones() {
    // a sound at (0, 0, 1) whose cone points `degrees` away from the listener
    let turned_by = |degrees: f64, inside, outside, volume| {
        let cone = turned(Vector::new(0.0, 0.0, -1.0), degrees.to_radians());
        heard(&Buffer { cone, inside_angle: inside, outside_angle: outside, outside_volume: volume, ..at(0.0, 0.0, 1.0) })
    };
    let decibels = |d: f64| 10f64.powf(d / 20.0);
    for (degrees, db) in [(0.0, 0.0), (29.9, 0.0), (45.0, -5.0), (60.0, -10.0), (75.0, -15.0), (90.1, -20.0), (180.0, -20.0)] {
        near(volume(turned_by(degrees, 60, 180, -2000)), decibels(db), 1e-6);
        near(volume(turned_by(-degrees, 60, 180, -2000)), decibels(db), 1e-6);
    }
    // no transition
    near(volume(turned_by(44.9, 90, 90, -600)), 1.0, 1e-6);
    near(volume(turned_by(45.1, 90, 90, -600)), decibels(-6.0), 1e-6);
    near(volume(turned_by(180.0, 0, 0, -10000)), 1e-5, 1e-9);
    // the whole circle, and no distance
    near(volume(turned_by(180.0, 360, 360, -10000)), 1.0, 1e-6);
    near(volume(heard(&Buffer { inside_angle: 0, outside_angle: 0, outside_volume: -10000, ..at(0.0, 0.0, 0.0) })), 1.0, 1e-6);
    let mut last = 2.0;
    for degree in 0..=180 {
        let v = volume(turned_by(f64::from(degree), 0, 360, -3000));
        assert!(v < last, "{degree}");
        last = v;
    }
}

#[test]
fn doppler_formula() {
    let c = SPEED_OF_SOUND;
    let pitch = |ears: f32, sound: f32, distance: f32, doppler: f32| {
        let l = Listener { velocity: Vector::new(0.0, 0.0, ears), distance, doppler, ..Listener::default() };
        place(&l, &Buffer { velocity: Vector::new(0.0, 0.0, sound), ..at(0.0, 0.0, 10.0) }, false).pitch
    };
    near(pitch(0.0, 0.0, 1.0, 1.0), 1.0, 0.0);
    near(pitch(0.0, -30.0, 1.0, 1.0), c / (c - 30.0), 1e-12); // the source comes
    near(pitch(0.0, 30.0, 1.0, 1.0), c / (c + 30.0), 1e-12); // and goes
    near(pitch(30.0, 0.0, 1.0, 1.0), (c + 30.0) / c, 1e-12); // the listener comes
    near(pitch(-30.0, 0.0, 1.0, 1.0), (c - 30.0) / c, 1e-12);
    near(pitch(20.0, 20.0, 1.0, 1.0), 1.0, 1e-12);
    near(pitch(10.0, -10.0, 3.0, 2.0), (c + 60.0) / (c - 60.0), 1e-12);
    near(pitch(100.0, -100.0, 1.0, 0.0), 1.0, 0.0);
    // faster than sound
    assert_eq!(pitch(0.0, -400.0, 1.0, 1.0), 4.0);
    assert_eq!(pitch(-400.0, 0.0, 1.0, 1.0), 0.25);
    assert_eq!(pitch(-400.0, -400.0, 1.0, 1.0), 0.25);
    assert_eq!(pitch(0.0, 1e30, 1.0, 10.0), 0.25);
    assert_eq!(pitch(f32::MAX, 0.0, f32::MAX, 10.0), 4.0);
    // across the line nothing changes
    near(heard(&Buffer { velocity: Vector::new(300.0, 300.0, 0.0), ..at(0.0, 0.0, 10.0) }).pitch, 1.0, 0.0);
}

#[test]
fn modes() {
    let mut l = Listener { position: Vector::new(100.0, -5.0, 3.0), velocity: Vector::new(9.0, 9.0, 9.0), ..Listener::default() };
    l.set_orientation(Vector::new(1.0, 2.0, 3.0), Vector::new(0.0, 1.0, 0.0));
    let b = Buffer { velocity: Vector::new(0.0, 5.0, -20.0), inside_angle: 90, outside_angle: 180, outside_volume: -900, ..at(2.0, 1.0, 3.0) };
    // relative to the head: as heard by the listener at rest in the origin
    assert_eq!(place(&l, &Buffer { mode: HEAD_RELATIVE, ..b }, false), heard(&b));
    // without 3D: a plain buffer, even far beyond the greatest distance
    let off = Buffer { mode: DISABLE, max: 2.0, ..b };
    assert_eq!(place(&l, &off, true), Placed { gains: [1.0, 1.0], pitch: 1.0 });
}

#[test]
fn hostile_parameters() {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let check = |l: &Listener, b: &Buffer, mute: bool| {
        let p = place(l, b, mute);
        assert!(p.gains.iter().all(|g| (0.0..=1.0).contains(g)), "{l:?} {b:?} {p:?}");
        assert!((PITCH.0..=PITCH.1).contains(&p.pitch), "{l:?} {b:?} {p:?}");
    };
    for i in 0..400_000 {
        let l = Listener {
            size: 64,
            position: r.hostile_vector(),
            velocity: r.hostile_vector(),
            front: r.hostile_vector(),
            top: r.hostile_vector(),
            distance: r.hostile(),
            rolloff: r.hostile(),
            doppler: r.hostile(),
        };
        let b = Buffer {
            size: 64,
            position: r.hostile_vector(),
            velocity: r.hostile_vector(),
            inside_angle: r.next() as u32 % 400,
            outside_angle: if i & 7 == 0 { r.next() as u32 } else { r.next() as u32 % 400 },
            cone: r.hostile_vector(),
            outside_volume: r.next() as i32 >> (i & 31),
            min: r.hostile(),
            max: r.hostile(),
            mode: r.next() as u32 % 4,
        };
        check(&l, &b, i & 1 != 0);
        // and what the setters make of the same values
        let (mut ears, mut buffer) = (Listener::default(), Buffer::default());
        ears.set_position(l.position);
        ears.set_velocity(l.velocity);
        ears.set_orientation(l.front, l.top);
        ears.set_distance(l.distance);
        ears.set_rolloff(l.rolloff);
        ears.set_doppler(l.doppler);
        buffer.set_position(b.position);
        buffer.set_velocity(b.velocity);
        buffer.set_angles(b.inside_angle, b.outside_angle);
        buffer.set_cone(b.cone);
        buffer.set_outside_volume(b.outside_volume);
        buffer.set_min(b.min);
        buffer.set_max(b.max);
        buffer.set_mode(b.mode);
        check(&ears, &buffer, i & 1 != 0);
    }
}
