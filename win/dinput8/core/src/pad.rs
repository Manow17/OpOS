//! A controller's objects, from its HID report descriptor, and their
//! values in a report.
//!
//! The objects come in this order: axes by number, hat switches, buttons,
//! collections. In the device's own data format each axis and each hat has
//! four bytes, then each button has one. The names are those of the HID
//! usage tables. Measured on Windows 11 with the HID devices of a PC that
//! had no controller (keyboards' media keys): buttons, then collections;
//! offsets, instances, types and names of both; nothing on vendor pages;
//! the order of buttons. That and Microsoft's documentation say nothing of
//! which axis the simulation page's usages are: see [`axis`].

use crate::object::*;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use opos_com::Guid;
use opos_hid::{Descriptor, Field, Kind};

/// The value of a hat switch that nobody pushes, as far as is known.
pub const CENTRED: i32 = i32::MIN;

/// DIDEVTYPE_HID and DI8DEVTYPE_*, in DIDEVICEINSTANCE's type.
/// Flags of a main item.
const CONSTANT: u16 = 1;
const VARIABLE: u16 = 2;

const TYPE_HID: u32 = 0x1_0000;
const JOYSTICK: u32 = 0x14;
const GAMEPAD: u32 = 0x15;
const DRIVING: u32 = 0x16;
const FLIGHT: u32 = 0x17;
/// Subtypes: DI8DEVTYPE_LIMITEDGAMESUBTYPE, the *_STANDARD ones and
/// FLIGHT_STICK, DRIVING_COMBINEDPEDALS and the two after it.
const LIMITED: u32 = 1;
const STANDARD: u32 = 2;
const COMBINED_PEDALS: u32 = 2;
const DUAL_PEDALS: u32 = 3;
const THREE_PEDALS: u32 = 4;
/// Buttons that a device must have not to be LIMITED. Microsoft documents
/// that there is a least number, not which; this one is OpOS's own.
const LEAST_BUTTONS: usize = 4;

/// HID usage pages, and usages on them.
const DESKTOP: u16 = 0x01;
const SIMULATION: u16 = 0x02;
const VENDOR: u16 = 0xFF00;
const USAGE_JOYSTICK: u16 = 0x04;
const USAGE_GAMEPAD: u16 = 0x05;
const USAGE_MULTI_AXIS: u16 = 0x08;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const HAT: u16 = 0x39;
const RUDDER: u16 = 0xBA;
const THROTTLE: u16 = 0xBB;
const ACCELERATOR: u16 = 0xC4;
const BRAKE: u16 = 0xC5;
const CLUTCH: u16 = 0xC6;
const STEERING: u16 = 0xC8;

/// [`Field::flags`]: the value is relative to the last one; the control
/// stays where it was put (a switch, not a push button).
const RELATIVE: u16 = 0x04;
const NO_PREFERRED: u16 = 0x20;

/// Objects of one kind, and values of an array field, looked at. More than
/// any controller has; a descriptor may claim tens of thousands.
const MOST: usize = 1024;
const MOST_LISTED: u16 = 64;

/// Where an object's value is.
#[derive(Clone, Copy)]
enum Place {
    /// Value `.1` of field `.0`: an axis or a hat switch.
    Value(usize, u16),
    /// The same, for a button.
    Pressed(usize, u16),
    /// A button that is down while one of the field's values is `.1`.
    Listed(usize, i32),
    /// A collection has none.
    Nothing,
}

/// A controller as DirectInput sees it.
pub struct Pad {
    /// In EnumObjects's order.
    pub objects: Vec<Object>,
    /// DIDEVICEINSTANCE's type, with its subtype and DIDEVTYPE_HID.
    pub dev_type: u32,
    /// The usage of its top-level collection, on the Generic Desktop page.
    pub usage: u16,
    /// Of each object.
    places: Vec<Place>,
    fields: Vec<Field>,
}

impl Pad {
    /// The first joystick, gamepad or multi-axis controller that the
    /// descriptor describes. With `motors`, its X and Y axes are what force
    /// feedback acts on.
    pub fn new(descriptor: Descriptor, motors: bool) -> Option<Pad> {
        let Descriptor { collections, fields } = descriptor;
        let wanted = |c: &opos_hid::Collection| c.parent.is_none() && c.page == DESKTOP && [USAGE_JOYSTICK, USAGE_GAMEPAD, USAGE_MULTI_AXIS].contains(&c.usage);
        let root = collections.iter().position(wanted)?;
        // The number in this tree of each collection that belongs to it.
        // (Parents come before their children.)
        let mut numbers: Vec<Option<u16>> = Vec::with_capacity(collections.len());
        let mut count = 0;
        for (i, c) in collections.iter().enumerate() {
            let inside = i == root || c.parent.is_some_and(|p| numbers.get(usize::from(p)).copied().flatten().is_some());
            numbers.push(inside.then_some(count));
            count += u16::from(inside);
        }

        let (mut axes, mut hats, mut buttons) = (Vec::new(), Vec::new(), Vec::new());
        for (at, f) in fields.iter().enumerate() {
            let Some(collection) = numbers.get(usize::from(f.collection)).copied().flatten() else { continue };
            if f.kind != Kind::Input || f.flags & CONSTANT != 0 || f.page >= VENDOR {
                continue;
            }
            let usages = f.usages.iter().copied().take(MOST).enumerate().filter(|&(_, usage)| usage != 0);
            if f.flags & VARIABLE == 0 {
                // An array: each usage is a button.
                buttons.extend(usages.map(|(i, usage)| (Place::Listed(at, f.logical.0.wrapping_add(i as i32)), object(f, usage, collection))));
                continue;
            }
            let mut found: Vec<_> = usages.filter(|&(i, _)| i < usize::from(f.count)).map(|(i, usage)| (i as u16, usage)).collect();
            // Usages listed one by one, not as a range, are numbered from
            // the last to the first (measured).
            if found.windows(2).any(|w| w[1].1 != w[0].1.wrapping_add(1)) {
                found.reverse();
            }
            for (i, usage) in found {
                let o = object(f, usage, collection);
                if f.bits == 1 {
                    buttons.push((Place::Pressed(at, i), o));
                } else if (f.page, usage) == (DESKTOP, HAT) {
                    hats.push((Place::Value(at, i), Object { guid: GUID_POV, name: "Hat Switch".to_string(), ..o }));
                } else if let Some((number, guid, name)) = axis(f.page, usage) {
                    axes.push((number, Place::Value(at, i), Object { guid, name: name.to_string(), ..o }));
                }
            }
        }
        axes.truncate(MOST);
        hats.truncate(MOST);
        buttons.truncate(MOST);

        let dev_type = dev_type(collections[root].usage, &axes, buttons.len());
        let mut pad = Pad { objects: Vec::new(), dev_type: dev_type | TYPE_HID, usage: collections[root].usage, places: Vec::new(), fields: Vec::new() };
        let mut offset = 0;
        // A second axis of a kind gets a number that is still free.
        let (mut taken, mut free) = (Vec::new(), FIRST_SLIDER);
        for (number, ..) in &mut axes {
            if taken.contains(number) {
                while taken.contains(&free) {
                    free += 1;
                }
                *number = free;
            }
            taken.push(*number);
        }
        axes.sort_by_key(|a| a.0);
        for (number, place, o) in axes {
            let relative = matches!(place, Place::Value(at, _) if fields[at].flags & RELATIVE != 0);
            let mut o = Object { offset, kind: if relative { RELAXIS } else { ABSAXIS } | number << 8, flags: DOI_ASPECTPOSITION, ..o };
            if motors && o.usage_page == DESKTOP && [USAGE_X, USAGE_Y].contains(&o.usage) {
                o.kind |= FFACTUATOR;
                o.flags |= DOI_FFACTUATOR;
                // One newton at most, in the steps real motors have.
                (o.max_force, o.force_resolution) = (1, 256);
            }
            pad.push(place, o);
            offset += 4;
        }
        for (i, (place, o)) in hats.into_iter().enumerate() {
            pad.push(place, Object { offset, kind: POV | (i as u32) << 8, ..o });
            offset += 4;
        }
        for (i, (place, o)) in buttons.into_iter().enumerate() {
            let switch = match place {
                Place::Pressed(at, _) => fields[at].flags & NO_PREFERRED != 0,
                _ => false,
            };
            let kind = if switch { TGLBUTTON } else { PSHBUTTON } | (i as u32) << 8;
            let name = button_name(o.usage_page, o.usage).map_or_else(|| format!("Button {i}"), str::to_string);
            pad.push(place, Object { guid: GUID_BUTTON, offset, kind, name, logical: (0, 1), physical: (0, 1), ..o });
            offset += 1;
        }
        for (c, number) in collections.iter().zip(&numbers) {
            let Some(number) = *number else { continue };
            let parent = c.parent.and_then(|p| numbers[usize::from(p)]).unwrap_or(0);
            let name = collection_name(c.page, c.usage).map_or_else(|| format!("Collection {number}"), |n| format!("Collection {number} - {n}"));
            let kind = COLLECTION | NODATA | u32::from(number) << 8;
            pad.push(Place::Nothing, Object { kind, name, usage_page: c.page, usage: c.usage, collection: parent, ..nothing() });
        }
        pad.fields = fields;
        Some(pad)
    }

    fn push(&mut self, place: Place, object: Object) {
        self.places.push(place);
        self.objects.push(object);
    }

    /// Each object's value before the first report: axes in the middle,
    /// hats centred, buttons up. A relative axis has not moved.
    pub fn rest(&self) -> Vec<i32> {
        let value = |o: &Object| match o {
            o if o.kind & RELAXIS != 0 => 0,
            o if o.is_axis() => ((i64::from(o.logical.0) + i64::from(o.logical.1)) / 2) as i32,
            o if o.is_pov() => CENTRED,
            _ => 0,
        };
        self.objects.iter().map(value).collect()
    }

    /// Takes what `report` says into `values`, which has one for each
    /// object: an axis's logical value, a button's 0 or 1, a hat's logical
    /// value or [`CENTRED`]. What is not in the report (it has another ID,
    /// or is too short) stays as it is, and so does a relative axis: see
    /// [`Pad::moved`].
    pub fn read(&self, report: &[u8], values: &mut [i32]) {
        for ((place, object), value) in self.places.iter().zip(&self.objects).zip(values) {
            let new = match *place {
                Place::Value(..) if object.kind & RELAXIS != 0 => None,
                Place::Value(at, i) => self.fields[at].get(report, i).map(|v| {
                    let null = object.is_pov() && (v < object.logical.0 || v > object.logical.1);
                    if null { CENTRED } else { v }
                }),
                Place::Pressed(at, i) => self.fields[at].get(report, i).map(|v| i32::from(v != 0)),
                Place::Listed(at, wanted) => {
                    let f = &self.fields[at];
                    f.get(report, 0).map(|_| i32::from((0..f.count.min(MOST_LISTED)).any(|i| f.get(report, i) == Some(wanted))))
                }
                Place::Nothing => None,
            };
            if let Some(new) = new {
                *value = new;
            }
        }
    }

    /// Whether it has relative axes, whose value is the sum of what the
    /// reports say.
    pub fn moves(&self) -> bool {
        self.objects.iter().any(|o| o.kind & RELAXIS != 0)
    }

    /// Adds the motion of the relative axes that `report` tells: for each
    /// report once, also for one like the last.
    pub fn moved(&self, report: &[u8], values: &mut [i32]) {
        for ((place, object), value) in self.places.iter().zip(&self.objects).zip(values) {
            if let Place::Value(at, i) = *place
                && object.kind & RELAXIS != 0
                && let Some(by) = self.fields[at].get(report, i)
            {
                *value = value.wrapping_add(by);
            }
        }
    }
}

/// An object without anything.
fn nothing() -> Object {
    Object {
        guid: GUID_UNKNOWN,
        offset: 0,
        kind: 0,
        flags: 0,
        name: String::new(),
        usage_page: 0,
        usage: 0,
        collection: 0,
        report_id: 0,
        dimension: 0,
        exponent: 0,
        max_force: 0,
        force_resolution: 0,
        logical: (0, 0),
        physical: (0, 0),
    }
}

/// What a field says of a control in it.
fn object(f: &Field, usage: u16, collection: u16) -> Object {
    Object {
        usage_page: f.page,
        usage,
        collection,
        report_id: u16::from(f.id),
        dimension: f.unit,
        // The 4-bit code of the HID specification.
        exponent: (f.exponent as u16) & 0xF,
        logical: f.logical,
        // Both 0: the same as the logical range (HID 1.11, 6.2.2.7).
        physical: if f.physical == (0, 0) { f.logical } else { f.physical },
        ..nothing()
    }
}

/// The number of the first slider; X, Y, Z, Rx, Ry and Rz come before it.
const FIRST_SLIDER: u32 = 6;

/// An axis's number, GUID and name. The simulation page's usages become the
/// axes that programs look for them on: a wheel steers with X, and its
/// pedals are Y and Rz; Rz is the rudder too (Microsoft's documentation of
/// JoystickState says so); throttle and clutch are sliders.
fn axis(page: u16, usage: u16) -> Option<(u32, Guid, &'static str)> {
    Some(match (page, usage) {
        (DESKTOP, USAGE_X) => (0, GUID_X, "X Axis"),
        (DESKTOP, USAGE_Y) => (1, GUID_Y, "Y Axis"),
        (DESKTOP, 0x32) => (2, GUID_Z, "Z Axis"),
        (DESKTOP, 0x33) => (3, GUID_RX, "X Rotation"),
        (DESKTOP, 0x34) => (4, GUID_RY, "Y Rotation"),
        (DESKTOP, 0x35) => (5, GUID_RZ, "Z Rotation"),
        (DESKTOP, 0x36) => (FIRST_SLIDER, GUID_SLIDER, "Slider"),
        (DESKTOP, 0x37) => (FIRST_SLIDER, GUID_SLIDER, "Dial"),
        (DESKTOP, 0x38) => (FIRST_SLIDER, GUID_SLIDER, "Wheel"),
        (SIMULATION, RUDDER) => (5, GUID_RZ, "Rudder"),
        (SIMULATION, THROTTLE) => (FIRST_SLIDER, GUID_SLIDER, "Throttle"),
        (SIMULATION, ACCELERATOR) => (1, GUID_Y, "Accelerator"),
        (SIMULATION, BRAKE) => (5, GUID_RZ, "Brake"),
        (SIMULATION, CLUTCH) => (FIRST_SLIDER, GUID_SLIDER, "Clutch"),
        (SIMULATION, STEERING) => (0, GUID_X, "Steering"),
        _ => return None,
    })
}

/// The name of a button that is not just a number.
fn button_name(page: u16, usage: u16) -> Option<&'static str> {
    Some(match (page, usage) {
        (DESKTOP, 0x3D) => "Start",
        (DESKTOP, 0x3E) => "Select",
        (DESKTOP, 0x81) => "System Power",
        (DESKTOP, 0x82) => "System Sleep",
        (DESKTOP, 0x83) => "System Wake Up",
        (DESKTOP, 0x85) => "System Main Menu",
        (DESKTOP, 0x90) => "D-pad Up",
        (DESKTOP, 0x91) => "D-pad Down",
        (DESKTOP, 0x92) => "D-pad Right",
        (DESKTOP, 0x93) => "D-pad Left",
        _ => return None,
    })
}

fn collection_name(page: u16, usage: u16) -> Option<&'static str> {
    Some(match (page, usage) {
        (DESKTOP, 0x01) => "Pointer",
        (DESKTOP, USAGE_JOYSTICK) => "Joystick",
        (DESKTOP, USAGE_GAMEPAD) => "Game Pad",
        (DESKTOP, USAGE_MULTI_AXIS) => "Multi-axis Controller",
        _ => return None,
    })
}

/// DI8DEVTYPE_* with its subtype: a steering axis makes a wheel, a rudder
/// with a throttle a flight stick, else the collection's usage decides.
fn dev_type(usage: u16, axes: &[(u32, Place, Object)], buttons: usize) -> u32 {
    let has = |page, usage| axes.iter().any(|a| a.2.usage_page == page && a.2.usage == usage);
    let simulates = |usage| has(SIMULATION, usage);
    let enough = |full: bool, subtype| if full && buttons >= LEAST_BUTTONS { subtype } else { LIMITED };
    let stick = has(DESKTOP, USAGE_X) && has(DESKTOP, USAGE_Y);
    let (kind, subtype) = if simulates(STEERING) {
        let pedals = [ACCELERATOR, BRAKE, CLUTCH].into_iter().filter(|&p| simulates(p)).count();
        (DRIVING, enough(pedals != 0, [COMBINED_PEDALS, COMBINED_PEDALS, DUAL_PEDALS, THREE_PEDALS][pedals]))
    } else if simulates(RUDDER) && simulates(THROTTLE) {
        (FLIGHT, enough(stick, STANDARD))
    } else {
        (if usage == USAGE_GAMEPAD { GAMEPAD } else { JOYSTICK }, enough(stick, STANDARD))
    };
    kind | subtype << 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use opos_hid::Collection;

    /// The button page.
    const BUTTONS: u16 = 0x09;

    fn field(bit: u32, bits: u8, page: u16, usages: Vec<u16>, logical: (i32, i32)) -> Field {
        let count = usages.len() as u16;
        Field { kind: Kind::Input, id: 0, bit, bits, count, flags: VARIABLE, page, usages, collection: 0, logical, physical: (0, 0), unit: 0, exponent: 0 }
    }

    fn device(usage: u16, fields: Vec<Field>) -> Descriptor {
        Descriptor { collections: vec![Collection { kind: 1, page: DESKTOP, usage, parent: None }], fields }
    }

    fn names(p: &Pad) -> Vec<&str> {
        p.objects.iter().map(|o| o.name.as_str()).collect()
    }

    /// An Xbox pad as `opos-hidp` describes it.
    fn xbox() -> Pad {
        Pad::new(opos_hidp::pad::descriptor(), true).unwrap()
    }

    #[test]
    fn an_xbox_pad() {
        let p = xbox();
        let mut expected = vec!["X Axis", "Y Axis", "Z Axis", "X Rotation", "Y Rotation", "Hat Switch"];
        let buttons: Vec<String> = (0..10).map(|i| format!("Button {i}")).collect();
        expected.extend(buttons.iter().map(String::as_str));
        expected.push("Collection 0 - Game Pad");
        assert_eq!(names(&p), expected);
        let kinds: Vec<u32> = p.objects.iter().map(|o| o.kind).collect();
        assert_eq!(kinds[..7], [0x100_0002, 0x100_0102, 0x202, 0x302, 0x402, 0x10, 0x4]);
        assert_eq!((kinds[15], kinds[16]), (0x904, 0xC0));
        let offsets: Vec<u32> = p.objects.iter().map(|o| o.offset).collect();
        assert_eq!(offsets, [0, 4, 8, 12, 16, 20, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 0]);
        assert_eq!((p.dev_type, p.usage), (0x1_0215, 5));
        assert_eq!((p.objects[0].flags, p.objects[2].flags, p.objects[6].flags), (0x101, 0x100, 0));
    }

    #[test]
    fn values_of_an_xbox_pad() {
        let p = xbox();
        let mut v = p.rest();
        assert_eq!(v[..7], [32_767, 32_767, 32_767, 32_767, 32_767, CENTRED, 0]);
        let mut r = [0u8; opos_hidp::pad::REPORT_BYTES];
        for (field, i, value) in [(0, 0, 1), (0, 1, 2), (0, 2, 3), (0, 3, 4), (0, 4, 65_535), (1, 9, 1), (2, 0, 8)] {
            assert!(opos_hidp::pad::descriptor().fields[field].set(&mut r, i, value));
        }
        p.read(&r, &mut v);
        assert_eq!(v, [1, 2, 65_535, 3, 4, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        // A hat outside its range is centred; a short report changes only
        // what it holds.
        p.read(&[7, 0, 9], &mut v);
        assert_eq!(v[..6], [7, 2, 65_535, 3, 4, 8]);
        p.read(&[0; 12], &mut v);
        assert_eq!(v[5], CENTRED);
    }

    #[test]
    fn a_wheel_and_a_flight_stick() {
        let wheel = device(USAGE_JOYSTICK, vec![field(0, 16, SIMULATION, vec![STEERING, ACCELERATOR, BRAKE, CLUTCH], (0, 65_535)), field(64, 1, BUTTONS, (1..=12).collect(), (0, 1))]);
        let p = Pad::new(wheel, true).unwrap();
        assert_eq!(names(&p)[..4], ["Steering", "Accelerator", "Brake", "Clutch"]);
        assert!((p.objects[0].guid, p.objects[2].guid, p.objects[3].guid) == (GUID_X, GUID_RZ, GUID_SLIDER));
        assert_eq!(p.dev_type, 0x1_0416);

        let mut fields = vec![field(0, 8, DESKTOP, vec![USAGE_X, USAGE_Y], (-127, 127)), field(16, 8, SIMULATION, vec![THROTTLE, RUDDER], (0, 255))];
        assert_eq!(Pad::new(device(USAGE_JOYSTICK, fields.clone()), false).unwrap().dev_type, 0x1_0117);
        fields.push(field(32, 1, BUTTONS, (1..=4).collect(), (0, 1)));
        assert_eq!(Pad::new(device(USAGE_JOYSTICK, fields.clone()), false).unwrap().dev_type, 0x1_0217);
        fields.remove(1);
        assert_eq!(Pad::new(device(USAGE_JOYSTICK, fields.clone()), false).unwrap().dev_type, 0x1_0214);
        assert_eq!(Pad::new(device(USAGE_GAMEPAD, fields), false).unwrap().dev_type, 0x1_0215);
    }

    #[test]
    fn second_axes_and_sliders_get_free_numbers() {
        let p = Pad::new(device(USAGE_JOYSTICK, vec![field(0, 8, DESKTOP, vec![0x36, USAGE_X, USAGE_X, 0x37], (0, 255))]), false).unwrap();
        let axes: Vec<_> = p.objects.iter().filter(|o| o.is_axis()).map(|o| (o.instance(), o.name.as_str(), o.offset)).collect();
        assert_eq!(axes, [(0, "X Axis", 0), (6, "Dial", 4), (7, "X Axis", 8), (8, "Slider", 12)]);
    }

    #[test]
    fn buttons_listed_one_by_one_run_backwards() {
        // (Measured: a microphone's keys, bit 0 first: E9 EA B5 B6 E2 B3 CD B7.)
        let listed = field(0, 1, 0x0C, vec![0xE9, 0xEA, 0xB5, 0xB6], (0, 1));
        let p = Pad::new(device(USAGE_GAMEPAD, vec![listed]), false).unwrap();
        let usages: Vec<u16> = p.objects.iter().filter(|o| o.is_button()).map(|o| o.usage).collect();
        assert_eq!(usages, [0xB6, 0xB5, 0xEA, 0xE9]);
        let mut v = p.rest();
        p.read(&[0b0001], &mut v);
        assert_eq!(v[..4], [0, 0, 0, 1]);
    }

    #[test]
    fn array_buttons() {
        let keys = Field { flags: 0, count: 2, ..field(0, 8, BUTTONS, (1..=5).collect(), (1, 5)) };
        let p = Pad::new(device(USAGE_GAMEPAD, vec![keys]), false).unwrap();
        let mut v = p.rest();
        p.read(&[5, 2], &mut v);
        assert_eq!(v, [0, 1, 0, 0, 1, 0]);
        p.read(&[0, 0], &mut v);
        assert_eq!(v, [0; 6]);
    }

    #[test]
    fn reports_with_ids_keep_the_others_values() {
        let a = Field { id: 1, ..field(0, 8, DESKTOP, vec![USAGE_X, USAGE_Y], (0, 255)) };
        let b = Field { id: 2, ..field(0, 1, BUTTONS, (1..=8).collect(), (0, 1)) };
        let p = Pad::new(device(USAGE_GAMEPAD, vec![a, b]), false).unwrap();
        let mut v = p.rest();
        p.read(&[1, 10, 20], &mut v);
        p.read(&[2, 0x80], &mut v);
        assert_eq!((v[0], v[1], v[2], v[9]), (10, 20, 0, 1));
        assert_eq!((p.objects[0].report_id, p.objects[2].report_id), (1, 2));
    }

    #[test]
    fn a_relative_axis_adds_up() {
        let stick = Field { id: 1, ..field(0, 8, DESKTOP, vec![USAGE_X], (0, 255)) };
        let dial = Field { id: 1, flags: VARIABLE | RELATIVE, ..field(8, 8, DESKTOP, vec![0x37], (-127, 127)) };
        let p = Pad::new(device(USAGE_GAMEPAD, vec![stick, dial]), false).unwrap();
        assert_eq!((p.objects[0].kind & RELAXIS, p.objects[1].kind & RELAXIS, p.moves()), (0, RELAXIS, true));
        assert!(!xbox().moves());
        let mut v = p.rest();
        assert_eq!(v[..2], [127, 0]);
        // Twice the same motion is twice as far; the state read again is none.
        for _ in 0..2 {
            p.read(&[1, 9, 5], &mut v);
            p.moved(&[1, 9, 5], &mut v);
            p.read(&[1, 9, 5], &mut v);
        }
        assert_eq!(v[..2], [9, 10]);
        p.moved(&[1, 200, 0xFD], &mut v);
        p.moved(&[2, 200, 50], &mut v);
        assert_eq!(v[..2], [9, 7]);
    }

    #[test]
    fn only_its_own_collection() {
        let mut d = device(0x02, vec![field(0, 8, DESKTOP, vec![USAGE_X], (0, 255))]);
        assert!(Pad::new(d.clone(), false).is_none());
        d.collections.push(Collection { kind: 1, page: DESKTOP, usage: USAGE_GAMEPAD, parent: None });
        d.collections.push(Collection { kind: 0, page: DESKTOP, usage: 0x01, parent: Some(1) });
        d.collections.push(Collection { kind: 2, page: DESKTOP, usage: 0, parent: Some(2) });
        d.fields.push(Field { collection: 2, ..field(8, 8, DESKTOP, vec![USAGE_Y], (0, 255)) });
        d.fields.push(Field { flags: VARIABLE | CONSTANT, collection: 1, ..field(16, 8, DESKTOP, vec![0x32], (0, 255)) });
        d.fields.push(Field { collection: 1, ..field(24, 8, VENDOR, vec![1], (0, 255)) });
        let p = Pad::new(d, false).unwrap();
        assert_eq!(names(&p), ["Y Axis", "Collection 0 - Game Pad", "Collection 1 - Pointer", "Collection 2"]);
        let collections: Vec<u16> = p.objects.iter().map(|o| o.collection).collect();
        assert_eq!(collections, [1, 0, 0, 1]);
        assert_eq!(p.dev_type, 0x1_0115);
    }

    #[test]
    fn a_hostile_descriptor() {
        let huge = Field { flags: 0, count: u16::MAX, usages: vec![7; 60_000], ..field(0, 32, BUTTONS, vec![], (i32::MAX, i32::MIN)) };
        let p = Pad::new(device(USAGE_GAMEPAD, vec![huge.clone(), huge]), true).unwrap();
        assert_eq!(p.objects.iter().filter(|o| o.is_button()).count(), MOST);
        p.read(&[0xFF; 64], &mut p.rest());
    }
}
