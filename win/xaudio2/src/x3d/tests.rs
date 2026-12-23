//! Windows's own answers, recorded from xaudio2_9.dll, and what is special
//! about them.

use super::*;
use core::ptr::null;

/// The orientations (front, top) the table numbers.
const ORIENTATIONS: [([f32; 3], [f32; 3]); 6] = [
    ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ([0.6, 0.0, 0.8], [0.0, 1.0, 0.0]),
    ([0.0, 0.6, 0.8], [0.0, 0.8, -0.6]),
    ([-0.48, 0.6, 0.64], [0.36, 0.8, -0.48]),
];

/// The curve of the cases with `curve`, for all five uses.
const CURVE: [(f32, f32); 4] = [(0.0, 1.2), (0.3, 0.7), (0.6, 0.9), (1.0, 0.2)];

/// What a field holds that nothing has written.
const UNTOUCHED: f32 = -77.0;

struct Case {
    mask: u32,
    flags: u32,
    /// Orientation, position, velocity.
    listener: (usize, [f32; 3], [f32; 3]),
    listener_cone: Option<[f32; 8]>,
    emitter: (usize, [f32; 3], [f32; 3]),
    emitter_cone: Option<[f32; 8]>,
    /// Inner radius, its angle, channel radius.
    radii: [f32; 3],
    azimuths: &'static [f32],
    curve: bool,
    /// Of the distance and of the Doppler shift.
    scalers: [f32; 2],
    matrix: &'static [f32],
    delays: [f32; 2],
    /// Filter (direct, reverb), reverb, Doppler, angle, distance, velocities.
    rest: [f32; 8],
}

/// The simplest case, to change parts of: a sound to the front right.
const PLAIN: Case = Case {
    mask: 0x3,
    flags: 0x7F,
    listener: (0, [0.0; 3], [0.0; 3]),
    listener_cone: None,
    emitter: (0, [1.0, 0.0, 2.0], [0.0; 3]),
    emitter_cone: None,
    radii: [0.0; 3],
    azimuths: &[0.0],
    curve: false,
    scalers: [1.0, 1.0],
    matrix: &[],
    delays: [0.0; 2],
    rest: [0.0; 8],
};

struct Answer {
    matrix: [f32; 32],
    delays: [f32; 8],
    rest: [f32; 8],
}

fn vector([x, y, z]: [f32; 3]) -> Vector {
    Vector { x, y, z }
}

fn cone(c: [f32; 8]) -> Cone {
    let [inner_angle, outer_angle, inner_volume, outer_volume, inner_lpf, outer_lpf, inner_reverb, outer_reverb] = c;
    Cone { inner_angle, outer_angle, inner_volume, outer_volume, inner_lpf, outer_lpf, inner_reverb, outer_reverb }
}

fn run(case: &Case) -> Answer {
    let mut answer = Answer { matrix: [UNTOUCHED; 32], delays: [UNTOUCHED; 8], rest: [UNTOUCHED; 8] };
    let cones = [case.listener_cone, case.emitter_cone].map(|c| c.map(cone));
    let points = CURVE.map(|(distance, setting)| CurvePoint { distance, setting });
    let curve = Curve { points: points.as_ptr(), count: points.len() as u32 };
    let curve: *const Curve = if case.curve { &curve } else { null() };
    let cone = |i: usize| cones[i].as_ref().map_or(null(), |c| c as *const Cone);
    let (orientation, position, velocity) = case.listener;
    let (front, top) = ORIENTATIONS[orientation];
    let listener = Listener { front: vector(front), top: vector(top), position: vector(position), velocity: vector(velocity), cone: cone(0) };
    let (orientation, position, velocity) = case.emitter;
    let (front, top) = ORIENTATIONS[orientation];
    let emitter = Emitter {
        cone: cone(1),
        front: vector(front),
        top: vector(top),
        position: vector(position),
        velocity: vector(velocity),
        inner_radius: case.radii[0],
        inner_radius_angle: case.radii[1],
        channels: case.azimuths.len() as u32,
        channel_radius: case.radii[2],
        azimuths: case.azimuths.as_ptr(),
        volume: curve,
        lfe: curve,
        lpf_direct: curve,
        lpf_reverb: curve,
        reverb: curve,
        distance_scaler: case.scalers[0],
        doppler_scaler: case.scalers[1],
    };
    let [lpf_direct, lpf_reverb, reverb, doppler, angle, distance, emitter_velocity, listener_velocity] = answer.rest;
    let mut settings = DspSettings {
        matrix: answer.matrix.as_mut_ptr(),
        delays: answer.delays.as_mut_ptr(),
        src_channels: emitter.channels,
        dst_channels: case.mask.count_ones(),
        lpf_direct,
        lpf_reverb,
        reverb,
        doppler,
        angle,
        distance,
        emitter_velocity,
        listener_velocity,
    };
    let mut handle = [0; 20];
    // SAFETY: everything pointed to is above and large enough (at most three
    // source channels and eight speakers).
    unsafe {
        assert_eq!(initialize(case.mask, 343.5, &mut handle), 0);
        calculate(&handle, &listener, &emitter, case.flags, &mut settings);
    }
    let s = settings;
    answer.rest = [s.lpf_direct, s.lpf_reverb, s.reverb, s.doppler, s.angle, s.distance, s.emitter_velocity, s.listener_velocity];
    answer
}

/// Within float rounding: the 5e-6 leave room for a sum of a few terms.
fn close(name: &str, case: usize, ours: &[f32], windows: &[f32]) {
    for (i, (a, b)) in ours.iter().zip(windows).enumerate() {
        assert!((a - b).abs() <= 5e-6 * b.abs().max(1.0), "case {case}: {name}[{i}] is {a}, on Windows {b}");
    }
}

#[test]
fn windows_answers() {
    for (i, case) in CASES.iter().enumerate() {
        let answer = run(case);
        close("matrix", i, &answer.matrix, case.matrix);
        assert!(answer.matrix[case.matrix.len()..].iter().all(|&v| v == UNTOUCHED));
        close("delays", i, &answer.delays, &case.delays[..case.mask.count_ones().min(2) as usize]);
        close("rest", i, &answer.rest, &case.rest);
    }
}

#[test]
fn structures_are_packed() {
    let sizes = [size_of::<Cone>(), size_of::<Listener>(), size_of::<Emitter>(), size_of::<DspSettings>(), size_of::<Curve>()];
    assert_eq!(sizes, [32, 56, 128, 56, 12]);
}

#[test]
fn handles() {
    let bytes = |mask, speed| {
        let mut handle = [0xCC; 20];
        // SAFETY: a handle of 20 bytes.
        unsafe { initialize(mask, speed, &mut handle) };
        core::array::from_fn::<u32, 5, _>(|i| u32::from_le_bytes(handle[4 * i..4 * i + 4].try_into().unwrap()))
    };
    assert_eq!(bytes(0x3F, 343.5), [0x3F, 6, 3, 0x43AB_C000, 0x43AB_BFFF]);
    assert_eq!(bytes(0xB, 1.0), [0xB, 3, 2, 0x3F80_0000, 0x3F7F_FFFF]);
    assert_eq!(bytes(0, 0.0), [0, 1, u32::MAX, 0, u32::MAX]);
    assert_eq!(bytes(u32::MAX, 1.0)[..3], [u32::MAX, 32, 3]);
}

#[test]
fn only_what_is_asked_for() {
    for bit in 0..7 {
        let answer = run(&Case { flags: 1 << bit, ..PLAIN });
        let written = answer.rest.map(|v| v != UNTOUCHED);
        let expected = [bit == 2, bit == 3, bit == 4, bit == 5, bit == 6, true, bit == 5, bit == 5];
        assert_eq!(written, expected, "flag {:#x}", 1 << bit);
        assert_eq!((answer.matrix[0] != UNTOUCHED, answer.delays[0] != UNTOUCHED), (bit == 0, bit == 1));
    }
}

#[test]
fn no_distance() {
    let answer = run(&Case { mask: 0x3F, emitter: (0, [0.0; 3], [9.0; 3]), ..PLAIN });
    assert_eq!(answer.matrix[..6], [0.2, 0.2, 0.2, 0.0, 0.2, 0.2]);
    assert_eq!(answer.delays[..2], [0.0, 0.0]);
    assert_eq!(answer.rest, [1.0, 0.75, 1.0, 1.0, FRAC_PI_2, 0.0, 0.0, 0.0]);
}

#[test]
fn velocities_stop_at_the_speed_of_sound() {
    let doppler = |emitter: f32, listener: f32| {
        run(&Case { listener: (0, [0.0; 3], [0.0, 0.0, listener]), emitter: (0, [0.0, 0.0, 10.0], [0.0, 0.0, emitter]), ..PLAIN }).rest[3]
    };
    assert_eq!([doppler(-343.5, 0.0), doppler(-1000.0, 0.0)], [11255808.0; 2]);
    assert_eq!([doppler(1000.0, 0.0), doppler(0.0, 1000.0), doppler(0.0, -1000.0)], [0.5, 2.0, 8.8843024e-8]);
}

/// Windows's mistakes that programs can hear or trip over.
#[test]
fn oddities() {
    let left = |mask| run(&Case { mask, emitter: (0, [-1.0, 0.0, 0.0], [0.0; 3]), ..PLAIN }).matrix;
    // Exactly to the left, 5.1 with side speakers plays at the front left.
    assert_eq!(left(0x60F)[..6], [1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(left(0x63F)[..8], [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    // Masks the header does not name play in channel 0.
    assert_eq!(left(0x7)[..3], [1.0, 0.0, 0.0]);
    // Quad has no centre speaker to leave out: the back speakers move up one
    // channel, the last one out of the matrix (Windows writes there).
    let back = run(&Case { mask: 0x33, flags: CALCULATE_MATRIX | CALCULATE_ZEROCENTER, emitter: (0, [0.5, 0.0, -2.0], [0.0; 3]), ..PLAIN }).matrix;
    assert_eq!((&back[..3], back[4]), (&[0.0; 3][..], UNTOUCHED));
    assert!((back[3] - 0.1819).abs() < 1e-4);
}

#[rustfmt::skip]
const CASES: &[Case] = &[
    Case { mask: 0x4, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [90.59, 76.82, 78.96]), listener_cone: None, emitter: (0, [-1.81, 4.51, 1.47], [24.3, -15.88, 14.51]), emitter_cone: None, radii: [0.0, 0.0, 2.33], azimuths: &[5.29], curve: false, scalers: [4.44, 1.0],
        matrix: &[0.8745123], delays: [0.0, 0.0], rest: [0.75, 0.75, 0.0, 1.2381219, 1.8645368, 5.0771155, 18.568045, -58.805344] },
    Case { mask: 0x3, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [-42.55, -80.39, -97.7]), listener_cone: Some([2.18, 2.49, 1.5, 0.53, 0.19, 0.37, 0.96, 1.08]), emitter: (4, [-0.59, -4.97, -4.19], [78.19, -1.94, -37.15]), emitter_cone: None, radii: [5.3, 0.5, 0.86], azimuths: &[0.56], curve: false, scalers: [1.99, 1.5],
        matrix: &[0.08645226, 0.07513167], delays: [0.0, 0.13943587], rest: [0.38, 0.38, 0.0, 1.4429227, 0.24394737, 6.527258, -18.25701, -127.77276] },
    Case { mask: 0xb, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [42.17, -27.29, -15.56]), listener_cone: None, emitter: (5, [2.04, 0.77, -4.75], [-20.25, 17.14, -0.31]), emitter_cone: Some([0.73, 3.18, 1.13, 0.9, 0.25, 0.46, 0.39, 0.63]), radii: [0.0, 0.0, 1.44], azimuths: &[5.82], curve: false, scalers: [4.63, 1.0],
        matrix: &[0.37605748, 0.570779, 0.0], delays: [0.39461955, 0.0], rest: [0.22938496, 0.22938496, 0.0, 1.093608, 0.8222154, 5.226567, 5.096978, -26.580257] },
    Case { mask: 0x107, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [92.55, 4.64, 34.1]), listener_cone: None, emitter: (0, [0.76, 2.66, 3.18], [43.46, -14.12, -71.52]), emitter_cone: None, radii: [7.8, 0.5, 0.37], azimuths: &[5.55], curve: true, scalers: [5.9, 1.5],
        matrix: &[0.056619167, 0.15565565, 0.2795409, 0.20799448], delays: [0.23244742, 0.0], rest: [0.69981015, 0.69981015, 0.69981015, 1.5769912, 2.4256299, 4.214926, 55.033756, -45.343243] },
    Case { mask: 0x33, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [9.13, 11.96, 33.95]), listener_cone: Some([3.01, 5.55, 0.65, 0.44, 0.13, 0.02, 0.98, 0.9]), emitter: (5, [-0.31, 4.29, 4.87], [-38.47, 59.96, 0.38]), emitter_cone: None, radii: [0.0, 0.0, 1.57], azimuths: &[2.88], curve: false, scalers: [4.43, 1.0],
        matrix: &[0.23569135, 0.2074812, 0.0, 0.0], delays: [0.0, 0.06352646], rest: [0.62, 0.62, 0.0, 0.9771504, 2.6877065, 6.4974685, -41.70927, -32.90737] },
    Case { mask: 0x3b, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [65.23, 61.59, 11.57]), listener_cone: None, emitter: (1, [-2.4, -0.14, 0.11], [81.45, 66.28, -36.67]), emitter_cone: Some([0.62, 5.76, 1.03, 1.18, 0.26, 0.23, 1.45, 1.45]), radii: [4.83, 0.5, 0.19], azimuths: &[5.29], curve: false, scalers: [2.87, 1.5],
        matrix: &[0.38130578, 0.14351659, 0.0, 0.34800124, 0.15717636], delays: [0.0, 0.9989513], rest: [0.20549522, 0.195, 0.23412433, 1.1311384, 0.07404992, 2.4065952, 86.75863, 68.10531] },
    Case { mask: 0x3f, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [-70.73, 83.3, -81.57]), listener_cone: None, emitter: (3, [-1.3, -3.05, 3.57], [-9.75, 9.32, 67.27]), emitter_cone: None, radii: [0.0, 0.0, 0.6], azimuths: &[3.83], curve: false, scalers: [1.85, 1.0],
        matrix: &[0.17330538, 0.0, 0.20640738, 0.0, 0.0, 0.0], delays: [0.0, 0.34216568], rest: [0.75, 0.75, 0.0, 0.64292186, 2.010973, 4.872104, -46.058723, 93.044174] },
    Case { mask: 0xff, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [27.08, -69.05, -37.31]), listener_cone: Some([3.09, 4.52, 0.2, 0.33, 0.29, 0.48, 1.31, 0.76]), emitter: (0, [2.52, 4.56, 1.68], [16.61, 53.91, 89.99]), emitter_cone: None, radii: [6.35, 0.5, 2.81], azimuths: &[0.53], curve: true, scalers: [6.48, 1.5],
        matrix: &[0.005974115, 0.04883952, 0.0006210861, 0.0, 0.027386269, 0.01026477, 0.0006210861, 0.0006210861], delays: [0.8320503, 0.0], rest: [0.18163964, 0.18163964, 0.6178479, 0.55793303, 1.8827268, 5.4741573, -80.17124, 56.50316] },
    Case { mask: 0x60f, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [4.01, -60.66, -97.17]), listener_cone: None, emitter: (4, [-1.94, -0.88, 3.08], [-78.77, 77.55, -89.72]), emitter_cone: Some([2.18, 2.22, 1.15, 0.04, 0.26, 0.16, 0.46, 0.49]), radii: [0.0, 0.0, 2.85], azimuths: &[0.76], curve: false, scalers: [5.0, 1.0],
        matrix: &[0.02704751, 0.0, 0.012952492, 0.0, 0.0, 0.0], delays: [0.0, 0.532959], rest: [0.13004066, 0.12, 0.1229982, 0.94343704, 2.114101, 3.7449164, 51.207497, 67.74042] },
    Case { mask: 0x63f, flags: 0x7f, listener: (0, [0.0, 0.0, 0.0], [-32.72, 19.64, 35.7]), listener_cone: None, emitter: (1, [-3.46, 0.2, -0.66], [-86.1, -20.17, -60.9]), emitter_cone: None, radii: [1.36, 0.5, 1.63], azimuths: &[5.79], curve: false, scalers: [6.87, 1.5],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.2836206, 0.0, 0.7163794, 0.0], delays: [0.0, 0.98228884], rest: [0.87161356, 0.75, 0.4864543, 0.78941274, 0.19673885, 3.528059, -94.68833, -26.523706] },
    Case { mask: 0x4, flags: 0x7f, listener: (3, [-3.11, 2.11, 3.78], [3.37, 91.32, -67.92]), listener_cone: Some([0.49, 2.6, 0.46, 0.52, 0.13, 0.25, 1.17, 0.62]), emitter: (5, [-3.71, 0.3, 2.85], [68.87, -22.01, -14.93]), emitter_cone: None, radii: [0.0, 0.0, 0.98], azimuths: &[2.94], curve: false, scalers: [4.37, 1.0],
        matrix: &[0.52], delays: [0.07047646, 0.0], rest: [0.6286295, 0.5, 0.31900117, 0.8427501, 0.8543779, 2.121556, -5.845234, 49.089252] },
    Case { mask: 0x3, flags: 0x7f, listener: (0, [2.97, 2.97, 3.16], [75.72, 29.14, -18.4]), listener_cone: None, emitter: (4, [3.48, -2.69, 4.54], [56.66, 69.9, 34.08]), emitter_cone: Some([2.21, 6.04, 0.24, 0.84, 0.29, 0.27, 0.16, 1.07]), radii: [5.54, 0.5, 0.64], azimuths: &[3.49], curve: true, scalers: [3.06, 1.5],
        matrix: &[0.025295127, 0.027466675], delays: [0.34665015, 0.0], rest: [0.05784127, 0.05784127, 0.039222077, 1.1647857, 1.1680752, 5.848085, 54.668667, 25.941343] },
    Case { mask: 0xb, flags: 0x2007f, listener: (2, [0.56, -3.99, -2.36], [51.82, 44.47, -62.9]), listener_cone: None, emitter: (5, [4.55, -3.29, 1.85], [26.02, 1.33, -44.64]), emitter_cone: None, radii: [0.0, 0.0, 0.94], azimuths: &[5.26, 1.83], curve: false, scalers: [2.83, 1.0],
        matrix: &[0.32465318, 0.34601247, 0.15973279, 0.13837352, 0.24219298, 0.24219298], delays: [0.0, 0.6878881], rest: [0.75, 0.75, 0.0, 1.0292485, 1.777522, 5.842448, 14.237798, 4.607352] },
    Case { mask: 0x107, flags: 0x1007f, listener: (0, [-0.88, 3.98, 2.77], [-95.4, -75.4, 37.17]), listener_cone: Some([3.81, 4.9, 0.98, 0.92, 0.46, 0.16, 0.32, 0.69]), emitter: (0, [-0.85, -4.85, -4.04], [15.3, 87.22, -29.94]), emitter_cone: None, radii: [8.03, 0.5, 2.06], azimuths: &[6.15], curve: false, scalers: [7.03, 1.5],
        matrix: &[0.0, 0.0017383397, 0.0, 0.5919064], delays: [0.0044052396, 0.0], rest: [0.4817766, 0.4817766, 0.0, 1.4907941, 0.91384596, 11.15105, 50.739815, -36.749214] },
    Case { mask: 0x33, flags: 0x7f, listener: (5, [-1.11, 4.47, -1.44], [39.06, -42.09, 91.66]), listener_cone: None, emitter: (2, [2.35, -0.63, -4.76], [59.97, -75.54, 53.58]), emitter_cone: Some([2.0, 5.67, 0.81, 0.51, 0.28, 0.36, 0.17, 0.93]), radii: [0.0, 0.0, 1.94], azimuths: &[0.74, 0.79, 2.22], curve: false, scalers: [5.59, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.46251115, 0.46408382, 0.3811133, 0.33602777, 0.3344551, 0.4174257], delays: [0.112636134, 0.0], rest: [0.75, 0.75, 0.0, 0.8689931, 2.0649269, 7.0002856, -59.263947, -6.4990764] },
    Case { mask: 0x3b, flags: 0x2007f, listener: (0, [0.78, -1.44, -1.16], [-74.96, 8.59, 32.31]), listener_cone: None, emitter: (3, [-2.61, -0.79, -2.8], [86.93, 36.75, -20.63]), emitter_cone: None, radii: [2.18, 0.5, 0.07], azimuths: &[1.6], curve: true, scalers: [2.94, 1.5],
        matrix: &[0.051622402, 0.0, 0.2, 0.14837761, 0.0], delays: [0.0, 0.90019286], rest: [0.2, 0.2, 0.2, 1.6952493, 0.5041978, 3.8215442, 62.009483, -54.09056] },
    Case { mask: 0x3f, flags: 0x7f, listener: (3, [-2.36, -1.85, 4.44], [30.04, 92.26, 2.81]), listener_cone: Some([1.99, 4.13, 0.02, 1.47, 0.24, 0.49, 1.02, 1.29]), emitter: (3, [0.94, 3.4, 0.53], [-46.96, 26.6, 50.91]), emitter_cone: None, radii: [0.0, 0.0, 2.72], azimuths: &[5.82], curve: false, scalers: [3.79, 1.0],
        matrix: &[0.0, 0.20252368, 0.0, 0.0, 0.0, 0.32367903], delays: [0.9745031, 0.0], rest: [0.33796448, 0.33796448, 0.0, 1.341567, 1.4135495, 7.330798, 29.243214, -78.09653] },
    Case { mask: 0xff, flags: 0x1007f, listener: (2, [0.62, -2.24, 3.61], [62.29, 79.4, 34.68]), listener_cone: None, emitter: (1, [-1.25, -0.41, -0.42], [-37.56, -68.34, -17.89]), emitter_cone: Some([0.03, 3.04, 0.53, 1.43, 0.26, 0.2, 0.06, 0.26]), radii: [5.37, 0.5, 0.8], azimuths: &[1.88, TWO_PI], curve: false, scalers: [6.0, 1.5],
        matrix: &[0.0, 0.0, 0.07391461, 0.0, 0.0, 0.0, 0.0, 1.0, 0.08156399, 0.0, 0.031638388, 0.0, 0.0, 0.0, 0.812883, 0.0], delays: [0.42091292, 0.0], rest: [0.7997974, 0.75, 0.19918966, 0.88527733, 1.1710452, 4.804862, -3.594631, 23.089256] },
    Case { mask: 0x60f, flags: 0x2007f, listener: (0, [0.33, 3.5, 1.96], [7.8, 94.22, 62.41]), listener_cone: None, emitter: (0, [-1.93, -4.55, -1.07], [32.35, 93.03, -79.02]), emitter_cone: None, radii: [0.0, 0.0, 1.17], azimuths: &[0.89], curve: false, scalers: [4.83, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.5431047, 0.36167085, 0.18143387], delays: [0.0, 0.5978815], rest: [0.75, 0.75, 0.0, 0.8452322, 1.2231292, 8.893312, 65.50673, 108.531136] },
    Case { mask: 0x63f, flags: 0x7f, listener: (2, [2.37, 1.62, -3.1], [-73.2, -22.28, 95.22]), listener_cone: Some([2.23, 5.9, 1.16, 1.16, 0.44, 0.27, 1.08, 0.04]), emitter: (0, [3.99, -2.05, -2.14], [25.96, 69.46, 29.56]), emitter_cone: None, radii: [1.23, 0.5, 0.35], azimuths: &[1.98, TWO_PI, 0.91], curve: true, scalers: [5.67, 1.5],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.78517956, 0.0, 0.39834222, 0.0, 0.5243906, 0.0, 0.0, 0.0, 0.38683736, 0.0, 0.26078892, 0.0, 0.0, 0.0], delays: [0.0, 0.8602916], rest: [0.31733203, 0.31733203, 0.39788046, 1.3145298, 1.8056824, 4.1249123, 44.724686, -13.235378] },
    Case { mask: 0x4, flags: 0x7f, listener: (5, [2.67, 3.42, -4.36], [-50.37, -78.75, -34.74]), listener_cone: None, emitter: (5, [-1.97, 0.32, 0.99], [-78.52, 67.44, -85.37]), emitter_cone: Some([1.65, 1.89, 0.18, 0.71, 0.25, 0.28, 0.37, 0.54]), radii: [0.0, 0.0, 2.75], azimuths: &[5.12], curve: false, scalers: [3.42, 1.0],
        matrix: &[0.3141026], delays: [0.0, 0.0], rest: [0.21000001, 0.21000001, 0.0, 1.2521002, 2.083362, 7.7305956, 38.9958, -37.769768] },
    Case { mask: 0x3, flags: 0x7f, listener: (0, [3.08, 2.78, -2.35], [12.32, -35.46, 79.62]), listener_cone: None, emitter: (0, [1.62, -3.32, -0.67], [31.41, -1.36, -37.26]), emitter_cone: None, radii: [4.7, 0.5, 2.6], azimuths: &[1.23], curve: false, scalers: [7.44, 1.5],
        matrix: &[0.67702216, 0.32297787], delays: [0.0, 0.6559562], rest: [0.78180844, 0.75, 0.12723374, 1.3116758, 1.8324983, 6.493381, 15.424845, -51.14137] },
    Case { mask: 0xb, flags: 0x7f, listener: (2, [3.32, 0.9, -2.87], [-13.74, -34.21, -76.43]), listener_cone: Some([1.68, 3.42, 0.5, 0.22, 0.39, 0.13, 0.86, 0.95]), emitter: (3, [-0.58, 0.67, 2.36], [-46.71, 73.36, -47.28]), emitter_cone: None, radii: [0.0, 0.0, 0.99], azimuths: &[2.51, 3.45], curve: false, scalers: [3.87, 1.0],
        matrix: &[0.039724465, 0.03799237, 0.09069677, 0.09242887, 0.0, 0.0], delays: [0.5977905, 0.0], rest: [0.62, 0.62, 0.0, 0.881367, 1.8571665, 6.5280776, 12.557783, 51.81841] },
    Case { mask: 0x107, flags: 0x7f, listener: (0, [2.67, -0.05, 1.78], [3.34, -15.11, 29.65]), listener_cone: None, emitter: (5, [1.33, 3.41, 2.64], [-87.99, -20.05, -65.41]), emitter_cone: Some([1.68, 4.41, 0.2, 0.87, 0.31, 0.42, 1.2, 1.28]), radii: [1.09, 0.5, 2.27], azimuths: &[3.03], curve: true, scalers: [5.45, 1.5],
        matrix: &[0.4115874, 0.071151055, 0.0, 0.14974934], delays: [0.0, 0.84158635], rest: [0.30533892, 0.30533892, 0.9305567, 0.9727722, 2.6030123, 3.8087795, 2.0266368, 8.206617] },
    Case { mask: 0x33, flags: 0x7f, listener: (5, [-1.73, 2.8, 2.91], [11.15, -62.47, 53.79]), listener_cone: None, emitter: (2, [0.15, 1.23, -1.31], [96.52, -68.83, 94.46]), emitter_cone: None, radii: [0.0, 0.0, 2.12], azimuths: &[5.92, 1.3, 4.23], curve: false, scalers: [1.59, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.20553318, 0.28748587, 0.12692702, 0.12033234, 0.03837962, 0.1989385], delays: [0.0, 0.22060072], rest: [0.75, 0.75, 0.0, 1.0007317, 2.6156993, 4.8793135, 22.35981, 22.124819] },
    Case { mask: 0x3b, flags: 0x7f, listener: (3, [0.22, 0.89, -3.67], [10.05, 2.69, -53.73]), listener_cone: Some([2.0, 2.16, 0.72, 0.73, 0.16, 0.13, 0.97, 0.2]), emitter: (5, [-4.72, 4.39, -4.56], [88.7, -5.85, 32.61]), emitter_cone: None, radii: [3.93, 0.5, 2.51], azimuths: &[3.02], curve: false, scalers: [4.26, 1.5],
        matrix: &[0.001360688, 0.03741382, 0.0, 0.45294872, 0.016473135], delays: [0.0, 0.68094003], rest: [0.62, 0.62, 0.0, 1.5420766, 2.2621627, 6.119289, 79.694855, -1.2399637] },
    Case { mask: 0x3f, flags: 0x7f, listener: (2, [0.12, 2.32, -1.96], [45.18, 29.09, 1.79]), listener_cone: None, emitter: (2, [0.82, 3.15, 3.63], [6.45, 71.6, 96.21]), emitter_cone: Some([3.87, 5.36, 1.46, 0.89, 0.24, 0.33, 0.54, 0.12]), radii: [0.0, 0.0, 2.39], azimuths: &[3.53], curve: false, scalers: [6.32, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.8214133, 0.63858676], delays: [0.0, 0.12425319], rest: [0.18593857, 0.17999999, 0.053447083, 0.7904533, 0.191846, 5.6944714, -105.67388, -11.550995] },
    Case { mask: 0xff, flags: 0x2007f, listener: (4, [3.68, 1.31, 4.26], [-14.2, 71.1, -74.7]), listener_cone: None, emitter: (4, [4.8, -4.71, -2.59], [-57.74, 72.26, 55.16]), emitter_cone: None, radii: [2.09, 0.5, 2.04], azimuths: &[4.5, TWO_PI], curve: true, scalers: [7.0, 1.5],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.2, 0.109180436, 0.0, 0.09081957, 0.0, 0.0, 0.0, 0.0, 0.0], delays: [0.12226108, 0.0], rest: [0.2, 0.2, 0.2, 1.7707168, 0.14459985, 9.187889, 95.50834, -7.3759065] },
    Case { mask: 0x60f, flags: 0x7f, listener: (2, [-1.08, 1.15, 0.39], [45.75, -73.75, 63.18]), listener_cone: Some([0.22, 4.96, 1.41, 0.27, 0.13, 0.27, 0.53, 0.69]), emitter: (5, [-3.48, 0.51, 4.8], [31.4, -87.78, 33.33]), emitter_cone: None, radii: [0.0, 0.0, 0.16], azimuths: &[1.17], curve: false, scalers: [2.3, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.045734845, 0.07695865], delays: [0.47801462, 0.0], rest: [0.48, 0.48, 0.0, 1.0472672, 2.3594003, 5.0613933, -25.250858, -42.6807] },
    Case { mask: 0x63f, flags: 0x1007f, listener: (1, [1.41, -0.1, 0.46], [8.55, -6.87, 49.43]), listener_cone: None, emitter: (3, [-4.71, -2.79, -1.36], [-69.0, -35.1, 42.96]), emitter_cone: Some([0.05, 0.25, 0.14, 0.88, 0.35, 0.41, 0.39, 1.14]), radii: [7.53, 0.5, 1.27], azimuths: &[1.03, TWO_PI, 1.2], curve: false, scalers: [4.03, 1.5],
        matrix: &[0.046057757, 0.0, 0.042275626, 0.019666255, 0.0, 0.016378878, 0.0, 0.0, 0.0, 0.0, 0.58166283, 0.0, 0.15438169, 0.0, 0.1460467, 0.36155713, 0.0, 0.37696165, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], delays: [0.28504807, 0.0], rest: [0.75, 0.75, 0.0, 0.7223273, 0.7375167, 6.9284124, -63.291813, 17.86965] },
    Case { mask: 0x4, flags: 0x7f, listener: (1, [-2.75, 4.68, -2.87], [-15.36, 71.23, 41.01]), listener_cone: None, emitter: (1, [-3.41, 4.92, -0.78], [93.69, 25.87, -11.9]), emitter_cone: None, radii: [0.0, 0.0, 1.82], azimuths: &[5.95], curve: false, scalers: [1.64, 1.0],
        matrix: &[0.7438196], delays: [0.0, 0.0], rest: [0.75, 0.75, 0.0, 1.2857908, 1.2667933, 2.2048357, 36.50957, -51.225456] },
    Case { mask: 0x3, flags: 0x7f, listener: (1, [-3.05, 2.56, -1.46], [-59.29, -13.28, 79.9]), listener_cone: Some([0.91, 5.63, 0.95, 0.4, 0.37, 0.2, 0.71, 0.69]), emitter: (5, [1.79, 1.88, -3.85], [93.16, -14.42, 9.38]), emitter_cone: None, radii: [3.83, 0.5, 2.95], azimuths: &[1.71], curve: true, scalers: [1.75, 1.5],
        matrix: &[0.07262499, 0.11685922], delays: [0.4427619, 0.0], rest: [0.0, 0.0, 0.14198124, 0.46135405, 0.6710821, 5.4405975, -80.55766, 86.184326] },
    Case { mask: 0xb, flags: 0x7f, listener: (1, [-2.77, -1.41, -1.23], [12.04, 50.98, 93.47]), listener_cone: None, emitter: (4, [1.33, -4.52, 1.98], [-84.23, -6.29, 9.22]), emitter_cone: Some([5.0, 5.16, 1.42, 1.22, 0.15, 0.04, 0.06, 0.79]), radii: [0.0, 0.0, 2.4], azimuths: &[2.84, 0.68], curve: false, scalers: [6.6, 1.0],
        matrix: &[0.5701032, 0.6818768, 0.42989683, 0.3181232, 0.0, 0.0], delays: [0.0, 0.6164636], rest: [0.770259, 0.75, 0.08103597, 1.2725159, 1.6867993, 6.0651627, 48.8338, -31.467398] },
    Case { mask: 0x107, flags: 0x1007f, listener: (3, [-0.21, -4.78, 3.98], [6.95, -49.01, 94.37]), listener_cone: None, emitter: (4, [-3.66, -3.95, -4.08], [49.79, -85.77, 20.39]), emitter_cone: None, radii: [8.71, 0.5, 2.72], azimuths: &[0.75], curve: false, scalers: [6.02, 1.5],
        matrix: &[0.012132194, 0.099336594, 0.0, 0.57211477], delays: [0.23678814, 0.0], rest: [0.75, 0.75, 0.0, 0.7402925, 0.82897085, 8.806531, 46.250675, 93.71204] },
    Case { mask: 0x33, flags: 0x7f, listener: (2, [-2.58, 2.17, -0.31], [-37.48, -91.74, -50.16]), listener_cone: Some([2.4, 2.99, 0.79, 0.75, 0.11, 0.37, 0.79, 1.18]), emitter: (3, [-2.57, -2.62, 3.61], [-63.14, -62.28, -77.26]), emitter_cone: None, radii: [0.0, 0.0, 2.3], azimuths: &[1.85, 5.4, 1.97], curve: false, scalers: [7.05, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.6263533, 0.34233898, 0.6017342, 0.123646654, 0.407661, 0.14826582], delays: [0.0, 0.0025510099], rest: [0.4105122, 0.38, 0.14401764, 1.1167415, 2.1032274, 6.1895556, 0.8351816, -39.168015] },
    Case { mask: 0x3b, flags: 0x7f, listener: (4, [-1.47, 3.7, -3.34], [17.31, 10.93, -8.54]), listener_cone: None, emitter: (0, [0.3, 0.63, 3.06], [61.55, 60.35, 61.04]), emitter_cone: Some([2.61, 6.13, 0.37, 0.08, 0.38, 0.08, 0.4, 0.56]), radii: [8.49, 0.5, 0.11], azimuths: &[1.6], curve: true, scalers: [5.95, 1.5],
        matrix: &[0.004137651, 0.012296948, 0.0, 0.003640897, 0.0015518102], delays: [0.47512397, 0.0], rest: [0.02182135, 0.02182135, 0.10889528, 0.81307876, 2.635911, 7.3155856, -42.96648, 7.869828] },
    Case { mask: 0x3f, flags: 0x2007f, listener: (5, [0.62, 3.99, 0.5], [38.77, 68.18, 3.1]), listener_cone: None, emitter: (5, [-4.64, 4.6, 4.79], [86.8, 91.39, 80.42]), emitter_cone: None, radii: [0.0, 0.0, 1.95], azimuths: &[6.08], curve: false, scalers: [7.8, 1.0],
        matrix: &[0.38763088, 0.0, 0.6123692, 1.0, 0.0, 0.0], delays: [0.0, 0.27843708], rest: [0.7815715, 0.75, 0.12628609, 0.9592043, 2.5446565, 6.8149686, 8.190544, 21.86971] },
    Case { mask: 0xff, flags: 0x1007f, listener: (0, [-4.09, 1.52, -2.21], [84.96, -85.74, 40.14]), listener_cone: Some([3.11, 3.39, 0.08, 0.53, 0.27, 0.23, 0.36, 0.02]), emitter: (2, [-4.93, 1.18, -4.56], [9.31, 9.49, 3.34]), emitter_cone: None, radii: [1.71, 0.5, 2.02], azimuths: &[2.42, TWO_PI], curve: false, scalers: [2.25, 1.5],
        matrix: &[0.1459885, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.4734641, 0.3274756, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], delays: [0.0, 0.3365901], rest: [0.52, 0.52, 0.0, 0.7891161, 2.7735462, 2.51867, 7.5023704, 54.212643] },
    Case { mask: 0x60f, flags: 0x7f, listener: (1, [0.59, 0.05, -1.63], [-81.52, -31.13, 49.57]), listener_cone: None, emitter: (1, [-2.21, 1.46, -3.31], [-73.94, 88.05, 72.53]), emitter_cone: Some([4.89, 5.17, 0.71, 1.04, 0.34, 0.16, 0.74, 0.17]), radii: [0.0, 0.0, 1.14], azimuths: &[0.01], curve: false, scalers: [7.76, 1.0],
        matrix: &[0.0, 0.0, 0.0, 0.0, 0.25667062, 0.45332932], delays: [0.51449573, 0.0], rest: [0.30104074, 0.255, 0.40082502, 0.9243598, 0.6644848, 3.556754, -58.854813, -28.420597] },
    Case { mask: 0x63f, flags: 0x2007f, listener: (3, [-0.81, 0.67, 0.12], [30.06, -52.4, -24.55]), listener_cone: None, emitter: (5, [-1.44, 2.43, 0.91], [-51.05, -39.25, 35.09]), emitter_cone: None, radii: [3.46, 0.5, 1.59], azimuths: &[4.27, TWO_PI, 3.56], curve: true, scalers: [7.81, 1.5],
        matrix: &[0.0120954225, 0.0, 0.06567462, 0.18076798, 0.0, 0.080348775, 0.08117393, 0.0, 0.18294269, 0.0, 0.7669156, 0.0, 0.38348812, 0.0, 0.1587613, 0.08519934, 0.0, 0.14783898, 0.0120954225, 0.0, 0.06567462, 0.0120954225, 0.0, 0.06567462], delays: [0.0, 0.96788996], rest: [0.7669156, 0.7669156, 0.7669156, 0.733595, 2.7350233, 2.0294335, 4.5320024, 64.331406] },
    Case { mask: 0x4, flags: 0x7f, listener: (2, [-3.24, -0.42, -4.03], [90.9, 86.55, -4.38]), listener_cone: Some([0.93, 5.9, 0.03, 0.91, 0.47, 0.19, 0.94, 0.67]), emitter: (5, [1.64, 2.5, -3.41], [-86.5, -99.2, 5.49]), emitter_cone: None, radii: [0.0, 0.0, 0.68], azimuths: &[0.76], curve: false, scalers: [3.27, 1.0],
        matrix: &[0.285944], delays: [0.0, 0.0], rest: [0.42962036, 0.42962036, 0.0, 2.1156561, 1.5369473, 5.7205944, 123.82982, -121.24657] },
    Case { mask: 0x3, flags: 0x7f, listener: (0, [4.53, -0.61, -0.56], [24.41, -6.1, 72.0]), listener_cone: None, emitter: (3, [4.4, -2.03, -0.54], [63.61, -79.67, 9.58]), emitter_cone: Some([1.28, 6.21, 0.44, 1.47, 0.5, 0.11, 1.04, 0.49]), radii: [2.84, 0.5, 0.39], azimuths: &[5.02], curve: false, scalers: [3.35, 1.5],
        matrix: &[0.43853992, 0.43521547], delays: [0.0, 0.98837173], rest: [0.3000294, 0.2518219, 0.46425834, 0.77266186, 1.5273067, 1.4260786, -73.66612, -4.8585653] },
    Case { mask: 0xb, flags: 0x2007f, listener: (4, [-2.92, 0.49, 4.12], [73.13, -9.57, -64.87]), listener_cone: None, emitter: (3, [0.38, -1.22, -2.36], [-39.6, 46.99, 64.96]), emitter_cone: None, radii: [0.0, 0.0, 2.01], azimuths: &[1.89, 5.32], curve: false, scalers: [1.88, 1.0],
        matrix: &[0.09144041, 0.092502125, 0.16022485, 0.15916313, 0.12583263, 0.12583263], delays: [0.46925923, 0.0], rest: [0.75, 0.75, 0.0, 1.6773467, 1.1275196, 7.4702406, 84.59884, -90.76699] },
    Case { mask: 0x107, flags: 0x7f, listener: (3, [-0.03, -4.41, -1.93], [-40.41, -17.2, 96.8]), listener_cone: Some([1.79, 5.94, 1.0, 1.44, 0.25, 0.42, 0.53, 0.58]), emitter: (5, [-0.03, -4.41, -1.93], [25.89, 6.97, 65.88]), emitter_cone: None, radii: [4.37, 0.5, 1.29], azimuths: &[1.39], curve: true, scalers: [5.36, 1.5],
        matrix: &[0.3, 0.3, 0.3, 0.3], delays: [0.0, 0.0], rest: [0.95000005, 0.95000005, 0.636, 1.0, 1.5707964, 0.0, 0.0, 0.0] },
];
