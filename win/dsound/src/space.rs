//! DirectSound's 3D: the parameters of buffers and of the listener with
//! what their setters accept, and where a sound is heard ([`place`]).
//!
//! **Parameters** ([`Buffer`], [`Listener`], [`Deferred`]) are as measured
//! on Windows 11 (win/tests/c/ds3d.c), to the last bit of what is read back:
//!
//! * Every refusal is E_INVALIDARG and changes nothing. A NaN is refused
//!   only by the distances and the directions; the factors, positions and
//!   velocities take it. Nothing compares the least distance with the
//!   greatest.
//! * Positions and velocities longer than the largest float are shortened to
//!   0.99 of it; directions come back with length 1.
//! * An orientation's top is made perpendicular to its front. One whose
//!   vectors do not span a plane once normalised is refused.
//! * SetAllParameters writes the normalised vectors into the caller's
//!   structure too, when it succeeds (deferred or not).
//! * A deferred setting is not seen by the getters until the commit, and an
//!   immediate one of the same parameter does not cancel it.
//!
//! **Placing** follows DirectSound's documentation, which gives the
//! behaviour but few formulas, and Windows's sound was not measured. Where
//! the documentation is silent, this file chooses:
//!
//! * *Distance*: full volume up to the least distance, then
//!   `min / (min + rolloff (d - min))`: documented as halved at each
//!   doubling (rolloff 1) and as unchanged beyond the greatest distance, or
//!   silent from there on with DSBCAPS_MUTE3DATMAXDISTANCE.
//! * *Cone*: full volume inside, the outside volume outside. Documented is a
//!   transition between the two; it is linear in decibels over the angle
//!   here. The angles are of whole cones, so half of each counts from the
//!   axis.
//! * *Left and right*: not documented. With `s` the sine of the direction's
//!   angle to the right of the listener's middle plane, the gains are
//!   `sqrt((1 - s) / 2)` and `sqrt((1 + s) / 2)`: constant power, equal
//!   (0.707) in front, behind, above, below and at no distance, one side
//!   alone at 90 degrees.
//! * *Doppler*: `(c + k a) / (c + k b)`, `a` and `b` the speeds along the line
//!   from the listener to the sound of the listener and of the sound, `k` the
//!   Doppler factor times the distance factor (metres in a unit, whose only
//!   use this is, as documented). DirectSound's documentation names no speed
//!   of sound; `c` is x3daudio.h's X3DAUDIO_SPEED_OF_SOUND, 343.5 m/s. The
//!   result is kept in 1/4 to 4, faster than sound included.
//! * *Modes*: a head-relative buffer's vectors are in the listener's frame
//!   (x right, y up, z ahead; its velocity relative to the listener). A
//!   disabled one is heard as a buffer without 3D, at full volume on both
//!   sides.
//!
//! Whatever [`place`] is given, gains are in 0 to 1 and the pitch in its
//! range: a vector that is not finite counts as zero (as the default, for a
//! direction), a NaN factor or distance as its default.

use opos_rtl::math;

#[cfg(test)]
mod tests;

/// DS_OK.
pub const OK: i32 = 0;
/// DSERR_INVALIDPARAM (E_INVALIDARG).
pub const INVALID: i32 = 0x8007_0057_u32 as i32;

/// DS3DMODE_NORMAL, DS3DMODE_HEADRELATIVE and DS3DMODE_DISABLE.
pub const NORMAL: u32 = 0;
pub const HEAD_RELATIVE: u32 = 1;
pub const DISABLE: u32 = 2;

/// DS3D_IMMEDIATE and DS3D_DEFERRED.
pub const IMMEDIATE: u32 = 0;
pub const DEFERRED: u32 = 1;

/// Metres a second (X3DAUDIO_SPEED_OF_SOUND).
pub const SPEED_OF_SOUND: f64 = 343.5;
/// The most a sound is slowed down and sped up by Doppler.
pub const PITCH: (f64, f64) = (0.25, 4.0);

/// D3DVECTOR.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// DS3DBUFFER.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buffer {
    pub size: u32,
    pub position: Vector,
    pub velocity: Vector,
    /// Degrees, 0 to 360.
    pub inside_angle: u32,
    pub outside_angle: u32,
    pub cone: Vector,
    /// Hundredths of a decibel, -10000 to 0.
    pub outside_volume: i32,
    pub min: f32,
    pub max: f32,
    pub mode: u32,
}

/// DS3DLISTENER.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub size: u32,
    pub position: Vector,
    pub velocity: Vector,
    pub front: Vector,
    pub top: Vector,
    /// Metres in a unit.
    pub distance: f32,
    pub rolloff: f32,
    pub doppler: f32,
}

const _: () = assert!(size_of::<Buffer>() == 64 && size_of::<Listener>() == 64);

const AHEAD: Vector = Vector::new(0.0, 0.0, 1.0);
const UP: Vector = Vector::new(0.0, 1.0, 0.0);

impl Vector {
    pub const fn new(x: f32, y: f32, z: f32) -> Vector {
        Vector { x, y, z }
    }

    fn length(self) -> f64 {
        length(self.wide())
    }

    fn wide(self) -> [f64; 3] {
        [self.x.into(), self.y.into(), self.z.into()]
    }

    fn scaled(self, by: f32) -> Vector {
        Vector::new(self.x * by, self.y * by, self.z * by)
    }

    /// At most as long as a float can say (an infinite component becomes a
    /// NaN and the finite ones 0, as in Windows).
    fn shortened(self) -> Vector {
        let length = self.length();
        if length > f64::from(f32::MAX) { self.scaled((0.99 * f64::from(f32::MAX) / length) as f32) } else { self }
    }

    /// The direction with length 1, or None for no direction (zero, NaN).
    /// Windows multiplies by the float nearest the reciprocal, which leaves
    /// lengths a few units in the last place off 1.
    fn direction(self) -> Option<Vector> {
        (self.length() > 0.0).then(|| {
            let v = self.shortened();
            v.scaled(1.0 / v.length() as f32)
        })
    }

    fn cross(self, o: Vector) -> Vector {
        Vector::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
}

/// Writes an accepted value; anything else is E_INVALIDARG.
fn accept<T>(to: &mut T, value: Option<T>) -> i32 {
    match value {
        Some(v) => {
            *to = v;
            OK
        }
        None => INVALID,
    }
}

impl Default for Buffer {
    fn default() -> Buffer {
        Buffer {
            size: 64,
            position: Vector::default(),
            velocity: Vector::default(),
            inside_angle: 360,
            outside_angle: 360,
            cone: AHEAD,
            outside_volume: 0,
            min: 1.0,
            max: 1e9,
            mode: NORMAL,
        }
    }
}

/// The setters: each returns the HRESULT and changes nothing when it fails.
impl Buffer {
    /// The marks of the parameters for [`Deferred::set`].
    pub const POSITION: u32 = 1;
    pub const VELOCITY: u32 = 1 << 1;
    pub const ANGLES: u32 = 1 << 2;
    pub const CONE: u32 = 1 << 3;
    pub const OUTSIDE_VOLUME: u32 = 1 << 4;
    pub const MIN: u32 = 1 << 5;
    pub const MAX: u32 = 1 << 6;
    pub const MODE: u32 = 1 << 7;
    pub const ALL: u32 = (1 << 8) - 1;

    pub fn set_position(&mut self, v: Vector) -> i32 {
        accept(&mut self.position, Some(v.shortened()))
    }

    pub fn set_velocity(&mut self, v: Vector) -> i32 {
        accept(&mut self.velocity, Some(v.shortened()))
    }

    pub fn set_angles(&mut self, inside: u32, outside: u32) -> i32 {
        if inside > outside || outside > 360 {
            return INVALID;
        }
        (self.inside_angle, self.outside_angle) = (inside, outside);
        OK
    }

    pub fn set_cone(&mut self, v: Vector) -> i32 {
        accept(&mut self.cone, v.direction())
    }

    pub fn set_outside_volume(&mut self, volume: i32) -> i32 {
        accept(&mut self.outside_volume, (-10000..=0).contains(&volume).then_some(volume))
    }

    pub fn set_min(&mut self, distance: f32) -> i32 {
        accept(&mut self.min, (distance > 0.0).then_some(distance))
    }

    pub fn set_max(&mut self, distance: f32) -> i32 {
        accept(&mut self.max, (distance > 0.0).then_some(distance))
    }

    pub fn set_mode(&mut self, mode: u32) -> i32 {
        accept(&mut self.mode, (mode <= DISABLE).then_some(mode))
    }

    /// SetAllParameters. On success `all` holds what was set, as Windows
    /// leaves the caller's structure.
    pub fn set_all(&mut self, all: &mut Buffer) -> i32 {
        let mut new = *all;
        let refused = all.size != 64
            || new.set_position(all.position) != OK
            || new.set_velocity(all.velocity) != OK
            || new.set_angles(all.inside_angle, all.outside_angle) != OK
            || new.set_cone(all.cone) != OK
            || new.set_outside_volume(all.outside_volume) != OK
            || new.set_min(all.min) != OK
            || new.set_max(all.max) != OK
            || new.set_mode(all.mode) != OK;
        if refused {
            return INVALID;
        }
        (*self, *all) = (new, new);
        OK
    }
}

impl Default for Listener {
    fn default() -> Listener {
        Listener { size: 64, position: Vector::default(), velocity: Vector::default(), front: AHEAD, top: UP, distance: 1.0, rolloff: 1.0, doppler: 1.0 }
    }
}

/// The setters: each returns the HRESULT and changes nothing when it fails.
impl Listener {
    /// The marks of the parameters for [`Deferred::set`].
    pub const POSITION: u32 = 1;
    pub const VELOCITY: u32 = 1 << 1;
    pub const ORIENTATION: u32 = 1 << 2;
    pub const DISTANCE: u32 = 1 << 3;
    pub const ROLLOFF: u32 = 1 << 4;
    pub const DOPPLER: u32 = 1 << 5;
    pub const ALL: u32 = (1 << 6) - 1;

    pub fn set_position(&mut self, v: Vector) -> i32 {
        accept(&mut self.position, Some(v.shortened()))
    }

    pub fn set_velocity(&mut self, v: Vector) -> i32 {
        accept(&mut self.velocity, Some(v.shortened()))
    }

    /// Windows crashes in this method when a vector normalises to NaNs or
    /// infinities (an infinite component, or a length under 2^-128); here
    /// they are stored, as Windows had done by then.
    pub fn set_orientation(&mut self, front: Vector, top: Vector) -> i32 {
        let (Some(front), Some(top)) = (front.direction(), top.direction()) else { return INVALID };
        let left = front.cross(top);
        if left == Vector::default() {
            return INVALID;
        }
        let top = left.cross(front).shortened();
        (self.front, self.top) = (front, top.scaled(1.0 / top.length() as f32));
        OK
    }

    pub fn set_distance(&mut self, metres: f32) -> i32 {
        accept(&mut self.distance, (metres.is_nan() || (f32::MIN_POSITIVE..=f32::MAX).contains(&metres)).then_some(metres))
    }

    pub fn set_rolloff(&mut self, factor: f32) -> i32 {
        accept(&mut self.rolloff, (factor.is_nan() || (0.0..=10.0).contains(&factor)).then_some(factor))
    }

    pub fn set_doppler(&mut self, factor: f32) -> i32 {
        accept(&mut self.doppler, (factor.is_nan() || (0.0..=10.0).contains(&factor)).then_some(factor))
    }

    /// SetAllParameters. On success `all` holds what was set, as Windows
    /// leaves the caller's structure.
    pub fn set_all(&mut self, all: &mut Listener) -> i32 {
        let mut new = *all;
        let refused = all.size != 64
            || new.set_position(all.position) != OK
            || new.set_velocity(all.velocity) != OK
            || new.set_orientation(all.front, all.top) != OK
            || new.set_distance(all.distance) != OK
            || new.set_rolloff(all.rolloff) != OK
            || new.set_doppler(all.doppler) != OK;
        if refused {
            return INVALID;
        }
        (*self, *all) = (new, new);
        OK
    }
}

/// Parameters of which marked ones can be taken from another set.
pub trait Parameters: Copy {
    fn take(&mut self, from: &Self, marks: u32);
}

impl Parameters for Buffer {
    fn take(&mut self, from: &Buffer, marks: u32) {
        let marked = |mark| marks & mark != 0;
        if marked(Buffer::POSITION) {
            self.position = from.position;
        }
        if marked(Buffer::VELOCITY) {
            self.velocity = from.velocity;
        }
        if marked(Buffer::ANGLES) {
            (self.inside_angle, self.outside_angle) = (from.inside_angle, from.outside_angle);
        }
        if marked(Buffer::CONE) {
            self.cone = from.cone;
        }
        if marked(Buffer::OUTSIDE_VOLUME) {
            self.outside_volume = from.outside_volume;
        }
        if marked(Buffer::MIN) {
            self.min = from.min;
        }
        if marked(Buffer::MAX) {
            self.max = from.max;
        }
        if marked(Buffer::MODE) {
            self.mode = from.mode;
        }
    }
}

impl Parameters for Listener {
    fn take(&mut self, from: &Listener, marks: u32) {
        let marked = |mark| marks & mark != 0;
        if marked(Listener::POSITION) {
            self.position = from.position;
        }
        if marked(Listener::VELOCITY) {
            self.velocity = from.velocity;
        }
        if marked(Listener::ORIENTATION) {
            (self.front, self.top) = (from.front, from.top);
        }
        if marked(Listener::DISTANCE) {
            self.distance = from.distance;
        }
        if marked(Listener::ROLLOFF) {
            self.rolloff = from.rolloff;
        }
        if marked(Listener::DOPPLER) {
            self.doppler = from.doppler;
        }
    }
}

/// Parameters with the settings that wait for CommitDeferredSettings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Deferred<P> {
    now: P,
    later: P,
    waiting: u32,
}

impl<P: Parameters> Deferred<P> {
    /// With nothing waiting (a duplicate starts like this from the
    /// original's [`Deferred::now`]).
    pub const fn new(now: P) -> Deferred<P> {
        Deferred { now, later: now, waiting: 0 }
    }

    /// The parameters in force, which the getters give.
    pub fn now(&self) -> &P {
        &self.now
    }

    /// One setter with its `dwApply`: `set` is the setter to call, `marks`
    /// the parameters it writes.
    /// `b.set(apply, Buffer::POSITION, |b| b.set_position(v))`.
    pub fn set(&mut self, apply: u32, marks: u32, set: impl FnOnce(&mut P) -> i32) -> i32 {
        match apply {
            IMMEDIATE => set(&mut self.now),
            DEFERRED => {
                let r = set(&mut self.later);
                if r == OK {
                    self.waiting |= marks;
                }
                r
            }
            _ => INVALID,
        }
    }

    /// CommitDeferredSettings's part for these parameters.
    pub fn commit(&mut self) {
        self.now.take(&self.later, self.waiting);
        self.waiting = 0;
    }
}

/// How a buffer is heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Left and right, 0 to 1.
    pub gains: [f32; 2],
    /// The factor on the playing rate, in [`PITCH`].
    pub pitch: f64,
}

/// Where `listener` hears `buffer`; `mute_at_max` is
/// DSBCAPS_MUTE3DATMAXDISTANCE.
pub fn place(listener: &Listener, buffer: &Buffer, mute_at_max: bool) -> Placed {
    if buffer.mode == DISABLE {
        return Placed { gains: [1.0, 1.0], pitch: 1.0 };
    }
    // the sound seen from the listener, the listener's right and both
    // velocities, in the world's frame or in the listener's
    let (from, right, ears) = if buffer.mode == HEAD_RELATIVE {
        ([0.0; 3], [1.0, 0.0, 0.0], [0.0; 3])
    } else {
        (finite(listener.position), right_of(listener), finite(listener.velocity))
    };
    let to = finite(buffer.position);
    let offset = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let distance = length(offset);
    let toward = unit(offset);

    let gain = attenuation(listener, buffer, distance, mute_at_max) * cone(buffer, toward);
    let side = toward.map_or(0.0, |t| dot(t, right).clamp(-1.0, 1.0));
    let ear = |s: f64| (gain * math::sqrt((1.0 + s) / 2.0).0) as f32;
    let pitch = toward.map_or(1.0, |t| doppler(listener, dot(ears, t), dot(finite(buffer.velocity), t)));
    Placed { gains: [ear(-side), ear(side)], pitch }
}

/// The volume left at a distance.
fn attenuation(listener: &Listener, buffer: &Buffer, distance: f64, mute_at_max: bool) -> f64 {
    let min = positive_or(buffer.min, 1.0);
    let max = positive_or(buffer.max, 1e9);
    if mute_at_max && distance >= max {
        return 0.0;
    }
    let beyond = distance.min(max) - min;
    if beyond > 0.0 { min / (min + factor(listener.rolloff) * beyond) } else { 1.0 }
}

/// The volume the buffer's cone leaves in the listener's direction;
/// `toward` points from the listener to the sound.
fn cone(buffer: &Buffer, toward: Option<[f64; 3]>) -> f64 {
    let (Some(t), Some(axis)) = (toward, unit(finite(buffer.cone))) else { return 1.0 };
    let outside = f64::from(buffer.outside_angle.min(360)) / 2.0;
    let inside = (f64::from(buffer.inside_angle) / 2.0).min(outside);
    if inside >= 180.0 {
        return 1.0;
    }
    let angle = math::acos((-dot(t, axis)).clamp(-1.0, 1.0)).0.to_degrees();
    let part = if angle <= inside {
        0.0
    } else if angle >= outside {
        1.0
    } else {
        (angle - inside) / (outside - inside)
    };
    math::pow(10.0, part * f64::from(buffer.outside_volume.clamp(-10000, 0)) / 2000.0).0
}

/// The change of pitch from the speeds (units a second) of the listener and
/// of the sound along the line from the first to the second.
fn doppler(listener: &Listener, ears: f64, sound: f64) -> f64 {
    let k = factor(listener.doppler) * positive_or(listener.distance, 1.0);
    let (ears, sound) = (SPEED_OF_SOUND + k * ears, SPEED_OF_SOUND + k * sound);
    if ears <= 0.0 {
        PITCH.0 // the listener outruns the sound
    } else if sound <= 0.0 {
        PITCH.1 // the source comes faster than its sound
    } else {
        (ears / sound).clamp(PITCH.0, PITCH.1)
    }
}

/// The listener's right: top x front, in left-handed coordinates.
fn right_of(listener: &Listener) -> [f64; 3] {
    let (t, f) = (finite(listener.top), finite(listener.front));
    let cross = [t[1] * f[2] - t[2] * f[1], t[2] * f[0] - t[0] * f[2], t[0] * f[1] - t[1] * f[0]];
    unit(cross).unwrap_or([1.0, 0.0, 0.0])
}

/// A vector's components, or zeros when one is not finite.
fn finite(v: Vector) -> [f64; 3] {
    let w = v.wide();
    if w.iter().all(|c| c.is_finite()) { w } else { [0.0; 3] }
}

/// A distance or distance factor; `default` for what no setter accepts and
/// for NaN. Infinity counts as the largest float.
fn positive_or(v: f32, default: f64) -> f64 {
    if v > 0.0 { f64::from(v.min(f32::MAX)) } else { default }
}

/// A rolloff or Doppler factor, 0 to 10; NaN is 1.
fn factor(v: f32) -> f64 {
    if v.is_nan() { 1.0 } else { f64::from(v).clamp(0.0, 10.0) }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(v: [f64; 3]) -> f64 {
    math::sqrt(dot(v, v)).0
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = length(v);
    (l > 0.0).then(|| v.map(|c| c / l))
}
