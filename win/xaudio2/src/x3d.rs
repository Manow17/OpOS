//! X3DAudio: where a sound is heard from. `X3DAudioCalculate` turns the
//! positions of a listener and an emitter into the volume of every source
//! channel in every speaker, two delays, two filter coefficients, a reverb
//! level and a Doppler factor. Pure mathematics, no sound device.
//!
//! Everything here was measured on Windows's xaudio2_9.dll; xaudio2_8.dll
//! answers bit for bit the same, X3DAudio1_7.dll the same formulas with
//! some sums taken in another order. The rounding steps are Windows's too,
//! down to which are done in double, so that most results are the same
//! bits. What the header does not say:
//!
//! - Speakers of the known masks stand on a circle; a sound between two of
//!   them goes to both, with weights in the ratio of the tangent of its
//!   place between them and the sum 1 (not constant power). Only the
//!   direction in the listener's horizontal plane counts. A mask that is
//!   not in the header plays in channel 0 alone.
//! - Inside the inner radius a part goes to the opposite direction, and
//!   inside half of it another part to all speakers alike. The radius
//!   grows with the emitter's height above the listener, by the sine of the
//!   radius angle, and shrinks with its depth below.
//! - Between a cone's two angles its values follow the cosine, not the
//!   angle. The emitter's cone multiplies the filter coefficients, the
//!   listener's is subtracted from them.
//! - Delays reach 1 ms whatever the speed of sound is, and are given for
//!   every mask.
//! - Up to 2^-23 units a distance is none: no direction, the inner values
//!   of the cones, a Doppler factor of 1.

use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use opos_rtl::math;

#[cfg(test)]
mod tests;

/// `X3DAUDIO_CALCULATE_*`: what to calculate.
pub const CALCULATE_MATRIX: u32 = 0x1;
pub const CALCULATE_DELAY: u32 = 0x2;
pub const CALCULATE_LPF_DIRECT: u32 = 0x4;
pub const CALCULATE_LPF_REVERB: u32 = 0x8;
pub const CALCULATE_REVERB: u32 = 0x10;
pub const CALCULATE_DOPPLER: u32 = 0x20;
pub const CALCULATE_EMITTER_ANGLE: u32 = 0x40;
/// Leave the front centre speaker silent.
pub const CALCULATE_ZEROCENTER: u32 = 0x1_0000;
/// Give the LFE speaker an equal mix of the source channels.
pub const CALCULATE_REDIRECT_TO_LFE: u32 = 0x2_0000;

/// The azimuth that says "this channel is an LFE channel".
const TWO_PI: f32 = 2.0 * PI;
/// Distances and angles up to this are zero.
const TINY: f32 = f32::EPSILON;

/// `X3DAUDIO_VECTOR`: x to the right, y up, z away from the viewer.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct Vector {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vector {
    fn sub(self, o: Vector) -> Vector {
        Vector { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z }
    }

    fn dot(self, o: Vector) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    fn cross(self, o: Vector) -> Vector {
        Vector { x: self.y * o.z - self.z * o.y, y: self.z * o.x - self.x * o.z, z: self.x * o.y - self.y * o.x }
    }

    fn length(self) -> f32 {
        let [x, y, z] = [self.x, self.y, self.z].map(f64::from);
        math::sqrt(x * x + y * y + z * z).0 as f32
    }
}

/// `X3DAUDIO_DISTANCE_CURVE_POINT`: a value at a normalized distance.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct CurvePoint {
    pub distance: f32,
    pub setting: f32,
}

/// `X3DAUDIO_DISTANCE_CURVE`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Curve {
    pub points: *const CurvePoint,
    pub count: u32,
}

/// `X3DAUDIO_CONE`: angles are whole angles, so half of one lies to each
/// side of the front.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct Cone {
    pub inner_angle: f32,
    pub outer_angle: f32,
    pub inner_volume: f32,
    pub outer_volume: f32,
    pub inner_lpf: f32,
    pub outer_lpf: f32,
    pub inner_reverb: f32,
    pub outer_reverb: f32,
}

/// `X3DAUDIO_LISTENER`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Listener {
    pub front: Vector,
    pub top: Vector,
    pub position: Vector,
    pub velocity: Vector,
    pub cone: *const Cone,
}

/// `X3DAUDIO_EMITTER`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Emitter {
    pub cone: *const Cone,
    pub front: Vector,
    pub top: Vector,
    pub position: Vector,
    pub velocity: Vector,
    pub inner_radius: f32,
    pub inner_radius_angle: f32,
    pub channels: u32,
    pub channel_radius: f32,
    pub azimuths: *const f32,
    pub volume: *const Curve,
    pub lfe: *const Curve,
    pub lpf_direct: *const Curve,
    pub lpf_reverb: *const Curve,
    pub reverb: *const Curve,
    pub distance_scaler: f32,
    pub doppler_scaler: f32,
}

/// `X3DAUDIO_DSP_SETTINGS`. Fields whose flag is absent keep what they held;
/// only the distance is always written.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct DspSettings {
    pub matrix: *mut f32,
    pub delays: *mut f32,
    pub src_channels: u32,
    pub dst_channels: u32,
    pub lpf_direct: f32,
    pub lpf_reverb: f32,
    pub reverb: f32,
    pub doppler: f32,
    pub angle: f32,
    pub distance: f32,
    pub emitter_velocity: f32,
    pub listener_velocity: f32,
}

/// What the 20 bytes of an `X3DAUDIO_HANDLE` hold.
#[derive(Clone, Copy)]
struct Handle {
    mask: u32,
    /// Speakers in the mask, at least 1.
    channels: u32,
    /// The LFE's channel, or `u32::MAX`.
    lfe: u32,
    speed: f32,
    /// The largest float below the speed: where velocities are clamped.
    top_speed: f32,
}

impl Handle {
    fn new(mask: u32, speed: f32) -> Handle {
        const LFE: u32 = 8;
        Handle {
            mask,
            channels: mask.count_ones().max(1),
            lfe: if mask & LFE != 0 { (mask & (LFE - 1)).count_ones() } else { u32::MAX },
            speed,
            top_speed: f32::from_bits(speed.to_bits().wrapping_sub(1)),
        }
    }

    fn to_bytes(self) -> [u8; 20] {
        let words = [self.mask, self.channels, self.lfe, self.speed.to_bits(), self.top_speed.to_bits()];
        let mut out = [0; 20];
        for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            to.copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn from_bytes(bytes: &[u8; 20]) -> Handle {
        let word = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        Handle { mask: word(0), channels: word(4), lfe: word(8), speed: f32::from_bits(word(12)), top_speed: f32::from_bits(word(16)) }
    }
}

/// `X3DAudioInitialize`. Windows checks nothing: any mask and any speed
/// make a handle and S_OK (X3DAudio1_7.dll returns nothing).
///
/// # Safety
/// `handle` is valid for writing 20 bytes.
pub unsafe fn initialize(mask: u32, speed: f32, handle: *mut [u8; 20]) -> i32 {
    // SAFETY: the caller's promise; bytes need no alignment.
    unsafe { handle.write(Handle::new(mask, speed).to_bytes()) };
    0
}

/// A speaker's channel and its azimuth, clockwise from the front, from -pi
/// to pi.
type Speaker = (usize, f32);

const DEG_22: f32 = PI / 8.0;
const DEG_45: f32 = FRAC_PI_4;
const DEG_90: f32 = FRAC_PI_2;
const DEG_135: f32 = 3.0 * FRAC_PI_4;

const MASK_5POINT1_SURROUND: u32 = 0x60F;

/// The channel of the front centre speaker in the layouts that have one.
const CENTER: usize = 2;

/// The speakers of a mask, clockwise. Masks the header does not name have
/// none: they are played like mono.
fn layout(mask: u32) -> &'static [Speaker] {
    match mask {
        // Stereo, 2.1
        0x3 | 0xB => &[(0, -DEG_90), (1, DEG_90)],
        // Surround
        0x107 => &[(0, -DEG_45), (2, 0.0), (1, DEG_45), (3, PI)],
        // Quad, 4.1
        0x33 => &[(2, -DEG_135), (0, -DEG_45), (1, DEG_45), (3, DEG_135)],
        0x3B => &[(3, -DEG_135), (0, -DEG_45), (1, DEG_45), (4, DEG_135)],
        // 5.1, 7.1
        0x3F => &[(4, -DEG_135), (0, -DEG_45), (2, 0.0), (1, DEG_45), (5, DEG_135)],
        0xFF => &[(4, -DEG_135), (0, -DEG_45), (6, -DEG_22), (2, 0.0), (7, DEG_22), (1, DEG_45), (5, DEG_135)],
        // 5.1 and 7.1 with side speakers
        MASK_5POINT1_SURROUND => &[(4, -DEG_90), (0, -DEG_45), (2, 0.0), (1, DEG_45), (5, DEG_90)],
        0x63F => &[(4, -DEG_135), (6, -DEG_90), (0, -DEG_45), (2, 0.0), (1, DEG_45), (7, DEG_90), (5, DEG_135)],
        _ => &[],
    }
}

/// The two parts of `volume` split at the `angle` of 0 to pi/2, in the
/// ratio of its tangent.
fn split(volume: f32, angle: f32) -> (f32, f32) {
    let tan = math::tanf(angle).0;
    let rest = volume / (1.0 + tan);
    (tan * rest, rest)
}

/// How far `to` is clockwise from `from`, less than a turn.
fn clockwise(from: f32, to: f32) -> f32 {
    let d = to - from;
    if d < 0.0 {
        d + TWO_PI
    } else if d >= TWO_PI {
        d - TWO_PI
    } else {
        d
    }
}

/// The volumes one source channel gets in the channels of a final mix.
type Gains = [f32; 32];

/// The final mix a sound is panned to.
struct Speakers {
    all: &'static [Speaker],
    handle: Handle,
    zero_center: bool,
    /// What Windows adds to the channels of the back speakers of quad and
    /// 4.1 when asked to leave out the centre speaker they do not have (it
    /// writes past the end of the matrix then; here the last one is lost).
    back_shift: usize,
}

impl Speakers {
    fn new(handle: Handle, zero_center: bool) -> Speakers {
        let all = layout(handle.mask);
        let has_center = all.iter().any(|s| s.1 == 0.0);
        Speakers { all, handle, zero_center, back_shift: usize::from(zero_center && !has_center) }
    }

    /// Adds a sound from the direction `azimuth`, from -pi to 2 pi.
    fn add_direction(&self, gains: &mut Gains, azimuth: f32, volume: f32) {
        let mut add = |channel: usize, part: f32| gains[if channel < CENTER { channel } else { channel + self.back_shift }] += part;
        let speakers = || self.all.iter().filter(|s| !(self.zero_center && s.1 == 0.0));
        let (Some(first), Some(last)) = (speakers().next(), speakers().next_back()) else {
            return add(0, volume);
        };
        let turned = if azimuth > PI { azimuth - TWO_PI } else { azimuth };
        let before = speakers().rfind(|s| s.1 <= turned).unwrap_or(last);
        let after = speakers().find(|s| s.1 > turned).unwrap_or(first);
        let (from_before, to_after) = (clockwise(before.1, azimuth), clockwise(azimuth, after.1));
        if self.handle.mask == MASK_5POINT1_SURROUND && azimuth == -DEG_90 {
            // Windows's mistake: exactly at the side left speaker, the front
            // left one plays.
            add(0, volume);
        } else if from_before < TINY {
            add(before.0, volume);
        } else if to_after < TINY {
            add(after.0, volume);
        } else {
            let (part_before, part_after) = split(volume, to_after * FRAC_PI_2 / (from_before + to_after));
            add(before.0, part_before);
            add(after.0, part_after);
        }
    }

    /// Leaves `directed` of the gains and lets the rest of the sound come
    /// from everywhere. Windows counts a centre speaker to leave out even in
    /// a mix that has none.
    fn spread(&self, gains: &mut Gains, volume: f32, directed: f32) {
        let lfe = self.handle.lfe as usize;
        let silent = u32::from(self.handle.lfe != u32::MAX) + u32::from(self.zero_center);
        let count = self.handle.channels.saturating_sub(silent);
        for (channel, gain) in gains.iter_mut().enumerate().take(self.handle.channels as usize) {
            if channel != lfe && !(self.zero_center && channel == CENTER) {
                *gain = *gain * directed + volume / count as f32 * (1.0 - directed);
            }
        }
    }

    /// The gains of a sound at `at`: `x` to the right, `y` up and `z` to
    /// the front of the listener.
    fn pan(&self, at: Vector, inner_radius: f32, inner_angle: f32, volume: f32) -> Gains {
        let mut gains = [0.0; 32];
        let distance = math::sqrtf(at.x * at.x + at.z * at.z).0;
        if distance <= TINY {
            self.spread(&mut gains, volume, 0.0);
            return gains;
        }
        let azimuth = math::atan2f(at.x, at.z).0;
        let radius = inner_radius + at.y * math::sinf(inner_angle).0;
        if distance < radius {
            let (opposite, direct) = split(volume, (radius - distance) * FRAC_PI_4 / radius);
            self.add_direction(&mut gains, azimuth, direct);
            self.add_direction(&mut gains, azimuth + PI, opposite);
        } else {
            self.add_direction(&mut gains, azimuth, volume);
        }
        let half_radius = (inner_radius * 0.5).max(3.0 * TINY);
        if distance < half_radius {
            self.spread(&mut gains, volume, (distance - TINY) / half_radius);
        }
        gains
    }
}

/// The value of `curve` at a normalized distance: linear between its points,
/// the last value after the last, the first line going on before the first.
fn curve_at(curve: &[CurvePoint], x: f32) -> f32 {
    let next = curve.iter().position(|p| x < p.distance);
    match (next, curve) {
        (None, [.., last]) => last.setting,
        (_, [only]) => only.setting,
        (Some(next), _) => {
            let (a, b) = (curve[next.max(1) - 1], curve[next.max(1)]);
            a.setting + (b.setting - a.setting) / (b.distance - a.distance) * (x - a.distance)
        }
        (None, []) => 1.0,
    }
}

/// A cone's three scalers in one direction.
#[derive(Clone, Copy)]
struct Scalers {
    volume: f32,
    lpf: f32,
    reverb: f32,
}

impl Cone {
    /// The scalers in a direction whose angle from the cone's front has the
    /// cosine `cos`: between the two cones they follow the cosine, not the
    /// angle. A cone of no width at all has only an outside.
    fn at(self, cos: f32) -> Scalers {
        let half_cos = |angle: f32| math::cosf(angle * 0.5).0;
        let (inner, outer) = (half_cos(self.inner_angle), half_cos(self.outer_angle));
        let between = |a: f32, b: f32| {
            if cos < outer || self.inner_angle == 0.0 && self.outer_angle == 0.0 {
                b
            } else if cos >= inner {
                a
            } else {
                a + (b - a) * ((inner - cos) / (inner - outer))
            }
        };
        Scalers {
            volume: between(self.inner_volume, self.outer_volume),
            lpf: between(self.inner_lpf, self.outer_lpf),
            reverb: between(self.inner_reverb, self.outer_reverb),
        }
    }
}

/// A float at any address.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Float(f32);

/// `count` elements at `data`, or none if it is null.
///
/// # Safety
/// A `data` that is not null points to `count` elements that stay and do not
/// change for `'a`.
unsafe fn slice<'a, T>(data: *const T, count: u32) -> &'a [T] {
    const { assert!(align_of::<T>() == 1) };
    if data.is_null() {
        return &[];
    }
    // SAFETY: the caller's promise; the element has no alignment.
    unsafe { core::slice::from_raw_parts(data, count as usize) }
}

/// The same to write to.
///
/// # Safety
/// As [`slice`], and nothing else uses the elements during `'a`.
unsafe fn slice_mut<'a>(data: *mut f32, count: usize) -> &'a mut [Float] {
    if data.is_null() {
        return &mut [];
    }
    // SAFETY: the caller's promise; a `Float` has no alignment.
    unsafe { core::slice::from_raw_parts_mut(data.cast::<Float>(), count) }
}

/// The points of an emitter's curve, or `None` for the default one.
///
/// # Safety
/// `curve` is null or points to a curve whose points can be read.
unsafe fn curve_points<'a>(curve: *const Curve) -> Option<&'a [CurvePoint]> {
    // SAFETY: the caller's promise; the structure has no alignment.
    unsafe { curve.as_ref().map(|c| slice(c.points, c.count)) }
}

/// `X3DAudioCalculate`.
///
/// # Safety
/// The four pointers are valid, `settings` for writing, and so is all they
/// point to that the `flags` ask for: cones, curves, `channels` azimuths, a
/// matrix of `src_channels * dst_channels` and `dst_channels` delays.
pub unsafe fn calculate(handle: *const [u8; 20], listener: *const Listener, emitter: *const Emitter, flags: u32, settings: *mut DspSettings) {
    // SAFETY: the caller's promise; none of the structures has an alignment.
    let (handle, listener, emitter, settings) = unsafe { (Handle::from_bytes(&*handle), *listener, *emitter, &mut *settings) };
    let wants = |flag: u32| flags & flag != 0;

    // From the emitter to the listener.
    let to_listener = listener.position.sub(emitter.position);
    let distance = to_listener.length();
    let near = distance <= TINY;
    settings.distance = distance;

    if wants(CALCULATE_EMITTER_ANGLE) {
        settings.angle = if near { FRAC_PI_2 } else { math::acosf((to_listener.dot(emitter.front) / distance).clamp(-1.0, 1.0)).0 };
    }
    if wants(CALCULATE_DOPPLER) {
        let along = |velocity: Vector| if near { 0.0 } else { to_listener.dot(velocity) / distance };
        let (from_emitter, from_listener) = (along(emitter.velocity), along(listener.velocity));
        let slowed = |velocity: f32| handle.speed - (emitter.doppler_scaler * velocity).min(handle.top_speed).max(-handle.top_speed);
        settings.emitter_velocity = from_emitter;
        settings.listener_velocity = from_listener;
        settings.doppler = if emitter.doppler_scaler == 0.0 { 1.0 } else { slowed(from_listener) / slowed(from_emitter) };
    }

    // Where the emitter is as the listener sees it.
    let right = listener.top.cross(listener.front);
    let seen = |at: Vector| Vector { x: at.dot(right), y: at.dot(listener.top), z: at.dot(listener.front) };
    let from_listener = emitter.position.sub(listener.position);

    if wants(CALCULATE_DELAY) {
        let at = seen(from_listener);
        let delays = if at.x.abs() <= TINY && at.z.abs() <= TINY {
            [0.0; 2]
        } else {
            let (x, z) = (f64::from(at.x), f64::from(at.z));
            let side = (x / math::sqrt(x * x + z * z).0) as f32;
            if side > 0.0 { [side, 0.0] } else { [0.0, -side] }
        };
        // SAFETY: the caller's promise.
        let to = unsafe { slice_mut(settings.delays, settings.dst_channels as usize) };
        for (to, delay) in to.iter_mut().zip(delays) {
            to.0 = delay;
        }
    }

    if !wants(CALCULATE_MATRIX | CALCULATE_LPF_DIRECT | CALCULATE_LPF_REVERB | CALCULATE_REVERB) {
        return;
    }
    let scaled = distance / emitter.distance_scaler;
    // SAFETY: the caller's promise; only one channel can have a cone.
    let emitter_cone = unsafe { if emitter.channels == 1 { emitter.cone.as_ref() } else { None } };
    let emitter_cone = emitter_cone.map(|c| c.at(if near { 1.0 } else { to_listener.dot(emitter.front) / distance }));
    // SAFETY: the caller's promise.
    let listener_cone = unsafe { listener.cone.as_ref() };
    let listener_cone = listener_cone.map(|c| c.at(if near { 1.0 } else { from_listener.dot(listener.front) / distance }));
    let through = |value: f32, part: fn(Scalers) -> f32| value * emitter_cone.map_or(1.0, part) * listener_cone.map_or(1.0, part);
    let filtered = |value: f32| {
        let value = value * emitter_cone.map_or(1.0, |c| c.lpf);
        listener_cone.map_or(value, |c| (value - c.lpf).max(0.0))
    };

    if wants(CALCULATE_LPF_DIRECT) {
        // SAFETY: the caller's promise.
        let curve = unsafe { curve_points(emitter.lpf_direct) };
        settings.lpf_direct = filtered(curve.map_or(1.0 - 0.25 * scaled.min(1.0), |c| curve_at(c, scaled)));
    }
    if wants(CALCULATE_LPF_REVERB) {
        // SAFETY: the caller's promise.
        let curve = unsafe { curve_points(emitter.lpf_reverb) };
        settings.lpf_reverb = filtered(curve.map_or(0.75, |c| curve_at(c, scaled)));
    }
    if wants(CALCULATE_REVERB) {
        // SAFETY: the caller's promise.
        let curve = unsafe { curve_points(emitter.reverb) };
        settings.reverb = through(curve.map_or(1.0 - scaled.min(1.0), |c| curve_at(c, scaled)), |c| c.reverb);
    }
    if !wants(CALCULATE_MATRIX) {
        return;
    }

    let level = |curve: Option<&[CurvePoint]>| curve.map_or(if scaled > 1.0 { 1.0 / scaled } else { 1.0 }, |c| curve_at(c, scaled));
    // SAFETY: the caller's promise.
    let (volume, lfe_level) = unsafe { (level(curve_points(emitter.volume)), level(curve_points(emitter.lfe))) };
    let volume = through(volume, |c| c.volume);
    let lfe_volume = through(lfe_level, |c| c.volume);
    // Windows forgets the listener's cone here if there are more channels.
    let redirected = if emitter.channels == 1 { lfe_volume } else { lfe_level / emitter.channels as f32 };
    // SAFETY: the caller's promise; one channel sits at the emitter itself.
    let azimuths = unsafe { slice(emitter.azimuths.cast::<Float>(), if emitter.channels > 1 { emitter.channels } else { 0 }) };
    let has_lfe = azimuths.iter().any(|a| a.0 == TWO_PI);
    let speakers = Speakers::new(handle, wants(CALCULATE_ZEROCENTER));
    let emitter_right = emitter.top.cross(emitter.front);
    let columns = settings.src_channels as usize;
    // SAFETY: the caller's promise.
    let matrix = unsafe { slice_mut(settings.matrix, columns * settings.dst_channels as usize) };

    for source in 0..emitter.channels as usize {
        let azimuth = azimuths.get(source).map(|a| a.0);
        let mut gains = [0.0; 32];
        if azimuth == Some(TWO_PI) {
            if let Some(gain) = gains.get_mut(handle.lfe as usize) {
                *gain = lfe_volume;
            }
        } else {
            let mut at = emitter.position;
            if let Some(azimuth) = azimuth {
                let (sin, cos) = (math::sinf(azimuth).0, math::cosf(azimuth).0);
                let (front, right, radius) = (emitter.front, emitter_right, emitter.channel_radius);
                at.x += front.x * radius * cos + right.x * radius * sin;
                at.y += front.y * radius * cos + right.y * radius * sin;
                at.z += front.z * radius * cos + right.z * radius * sin;
            }
            let at = at.sub(listener.position);
            gains = speakers.pan(seen(at), emitter.inner_radius, emitter.inner_radius_angle, volume);
            if wants(CALCULATE_REDIRECT_TO_LFE)
                && !has_lfe
                && let Some(gain) = gains.get_mut(handle.lfe as usize)
            {
                *gain = redirected;
            }
        }
        for (cell, gain) in matrix.iter_mut().skip(source).step_by(columns.max(1)).zip(gains) {
            cell.0 = gain;
        }
    }
}
