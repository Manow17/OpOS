//! Collections like those measured on Windows (a mouse, a consumer
//! control, a system control, vendor arrays), a gamepad, a boot keyboard and
//! OpOS's own pad, and damaged blocks and reports. "Windows" in a comment:
//! the numbers are what Windows 11 answered for such a device.

use crate::Status;
use crate::caps::{Filter, FieldCaps};
use crate::pad;
use crate::preparsed::{HEADER_BYTES, Preparsed, build};
use crate::query::{ButtonData, Data, Place, UsageAndPage, usage_list_difference};
use crate::scan::translate;
use alloc::vec;
use alloc::vec::Vec;
use opos_hid::{Collection, Descriptor, Field, Kind};
use opos_winabi::pads::PadState;

const VARIABLE: u16 = 2;
const RELATIVE: u16 = 4;
const NULL: u16 = 0x40;

/// An input item of collection 0 without an ID or a physical range.
fn item(bit: u32, bits: u8, count: u16, flags: u16, page: u16, usages: Vec<u16>, logical: (i32, i32)) -> Field {
    Field { kind: Kind::Input, id: 0, bit, bits, count, flags, page, usages, collection: 0, logical, physical: (0, 0), unit: 0, exponent: 0 }
}

fn collection(kind: u8, page: u16, usage: u16, parent: Option<u16>) -> Collection {
    Collection { kind, page, usage, parent }
}

fn application(page: u16, usage: u16, fields: Vec<Field>) -> Vec<u8> {
    build(&Descriptor { collections: vec![collection(1, page, usage, None)], fields }, 0)
}

fn open(block: &[u8]) -> Preparsed<'_> {
    Preparsed::from_bytes(block).expect("a sound block")
}

fn at(page: u16) -> Place {
    Place { kind: 0, page, collection: 0 }
}

/// 16 buttons, X and Y, wheel, pan; five bytes of a vendor's array.
fn mouse() -> Vec<u8> {
    let inner = |f: Field| Field { collection: 1, ..f };
    let fields = vec![
        inner(item(0, 1, 16, VARIABLE, 9, (1..=16).collect(), (0, 1))),
        inner(item(16, 16, 2, VARIABLE | RELATIVE, 1, vec![0x30, 0x31], (-32767, 32767))),
        inner(item(48, 8, 1, VARIABLE | RELATIVE, 1, vec![0x38], (-127, 127))),
        inner(item(56, 8, 1, VARIABLE | RELATIVE, 0xC, vec![0x238], (-127, 127))),
        item(64, 8, 5, 0, 0xFF00, vec![0xF1], (0, 255)),
    ];
    build(&Descriptor { collections: vec![collection(1, 1, 2, None), collection(0, 1, 1, Some(0))], fields }, 0)
}

/// Two slots for the usages 1 to 0x2FF, report 3.
fn consumer() -> Vec<u8> {
    application(0xC, 1, vec![Field { id: 3, ..item(0, 16, 2, 0, 0xC, (1..=0x2FF).collect(), (1, 0x2FF)) }])
}

fn usages(p: &Preparsed, place: Place, room: usize, report: &[u8]) -> (Result<(), Status>, u32, Vec<u16>) {
    let mut list = vec![0xCCCC; room];
    let mut length = room as u32;
    let result = p.get_usages(place, &mut list, &mut length, report);
    (result, length, list)
}

// --------------------------------------------------------------- caps ----

#[test]
fn a_mouse_has_windows_caps() {
    let block = mouse();
    let p = open(&block);
    assert_eq!((p.page(), p.usage(), p.node_count()), (1, 2, 2));
    assert_eq!([0, 1, 2].map(|t| p.report_bytes(t)), [14, 0, 0]);
    assert_eq!([0, 1, 2].map(|what| p.count(0, what)), [2, 4, 21]);
    let of = |button| p.caps(0).filter(|c| c.button == button).map(|c| (c.page, c.usages, c.indices, c.count, c.collection)).collect::<Vec<_>>();
    assert_eq!(of(true), [(9, (1, 16), (0, 15), 1, 1), (0xFF00, (0xF1, 0xF1), (20, 20), 5, 0)]);
    // One item's usages from the last to the first.
    assert_eq!(of(false), [(1, (0x31, 0x31), (16, 16), 1, 1), (1, (0x30, 0x30), (17, 17), 1, 1), (1, (0x38, 0x38), (18, 18), 1, 1), (0xC, (0x238, 0x238), (19, 19), 1, 1)]);
    assert_eq!((p.max_usages(0, 0), p.max_usages(0, 9), p.max_usages(0, 1), p.max_usages(3, 0)), (21, 16, 0, 0));
    assert_eq!((p.max_data(0), p.max_data(1), p.max_data(3)), (25, 0, 0));
}

#[test]
fn caps_are_filtered_and_written_in_hidpi_layout() {
    let block = mouse();
    let p = open(&block);
    let all = Filter { page: 0, collection: 0, usage: 0 };
    let get = |buttons, kind, filter, room: usize| {
        let mut out = vec![[0xCC; 72]; room];
        let mut length = room as u16;
        let result = p.field_caps(buttons, kind, filter, &mut out, &mut length);
        (result, length, out)
    };
    assert_eq!(get(true, 0, all, 5).1, 2);
    assert_eq!(get(true, 0, Filter { usage: 3, ..all }, 5).1, 1);
    assert_eq!(get(true, 0, Filter { collection: 0xFFFF, ..all }, 5).1, 1);
    assert_eq!(get(false, 0, Filter { page: 1, ..all }, 5).1, 3);
    let refused = |r: (Result<(), Status>, u16, Vec<FieldCaps>)| (r.0, r.1);
    assert_eq!(refused(get(true, 0, Filter { usage: 17, ..all }, 5)), (Err(Status::USAGE_NOT_FOUND), 0));
    assert_eq!(refused(get(true, 1, all, 5)), (Err(Status::USAGE_NOT_FOUND), 0));
    assert_eq!(refused(get(true, 3, all, 5)), (Err(Status::INVALID_REPORT_TYPE), 5));
    assert_eq!(refused(get(false, 0, all, 2)), (Err(Status::BUFFER_TOO_SMALL), 4));

    let x = get(false, 0, Filter { usage: 0x30, ..all }, 1).2[0];
    let word = |at: usize| u16::from_le_bytes([x[at], x[at + 1]]);
    let long = |at: usize| i32::from_le_bytes([x[at], x[at + 1], x[at + 2], x[at + 3]]);
    assert_eq!([0, 2, 4, 6, 8, 10].map(word), [1, 0, 6, 1, 1, 1]);
    assert_eq!(x[12..18], [0, 0, 0, 0, 0, 0xCC], "no range, relative, no null state; Reserved left alone");
    assert_eq!([18, 20].map(word), [16, 1]);
    assert_eq!([32, 36, 40, 44, 48, 52].map(long), [0, 0, -32767, 32767, 0, 0]);
    assert_eq!([56, 58, 60, 62, 64, 66, 68, 70].map(word), [0x30, 0x30, 0, 0, 0, 0, 17, 17]);

    let mut caps = [0xCC; 64];
    p.get_caps(&mut caps);
    let word = |at: usize| u16::from_le_bytes([caps[at], caps[at + 1]]);
    assert_eq!([0, 2, 4, 6, 8, 10, 42, 44, 46, 48, 50, 52].map(word), [2, 1, 14, 0, 0, 0, 0, 2, 2, 4, 21, 0]);
}

#[test]
fn collections_are_linked_from_the_last_to_the_first() {
    let collections = vec![
        collection(1, 0xC, 1, None),
        collection(1, 1, 5, None),
        collection(0, 1, 1, Some(1)),
        collection(2, 1, 2, Some(2)),
        collection(0, 1, 3, Some(1)),
        collection(0, 0xC, 4, Some(0)),
        collection(0, 1, 6, Some(1)),
    ];
    let fields = vec![Field { collection: 3, ..item(0, 8, 1, VARIABLE, 1, vec![0x30], (0, 255)) }, item(8, 8, 1, VARIABLE, 1, vec![0x31], (0, 255))];
    let block = build(&Descriptor { collections, fields }, 1);
    let p = open(&block);
    let nodes: Vec<_> = p.nodes().map(|n| (n.usage, n.parent, n.children, n.next, n.first, n.kind)).collect();
    assert_eq!(nodes, [(5, 0, 3, 0, 4, 1), (1, 0, 1, 0, 2, 0), (2, 1, 0, 0, 0, 2), (3, 0, 0, 1, 0, 0), (6, 0, 0, 3, 0, 0)]);
    // The other top-level collection's field is not here.
    assert_eq!(p.caps(0).map(|c| (c.usages.0, c.collection)).collect::<Vec<_>>(), [(0x30, 2)]);

    let mut out = [[0xFF; 24]; 6];
    let mut length = 6;
    assert_eq!(p.link_nodes(&mut out, &mut length), Ok(()));
    assert_eq!((length, out[4][0], out[4][12..].to_vec()), (5, 6, vec![0, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    assert_eq!(p.link_nodes(&mut out[..1], &mut length), Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(length, 5);
    assert_eq!(open(&build(&Descriptor { collections: vec![], fields: vec![] }, 0)).node_count(), 0);
}

// ------------------------------------------------------------ buttons ----

#[test]
fn a_mouse_reads_as_on_windows() {
    let block = mouse();
    let p = open(&block);
    let mut r = [0; 15];
    r[1] = 5;
    r[2] = 0x80;
    let get = |place, room, report: &[u8]| usages(&p, place, room, report);
    assert_eq!(get(at(9), 5, &r[..14]), (Ok(()), 3, vec![1, 3, 16, 0, 0]));
    assert_eq!(get(at(9), 2, &r[..14]), (Err(Status::BUFFER_TOO_SMALL), 3, vec![1, 3]));
    assert_eq!(get(at(7), 1, &r[..14]), (Err(Status::USAGE_NOT_FOUND), 0, vec![0]));
    assert_eq!(get(at(1), 1, &r[..14]), (Err(Status::USAGE_NOT_FOUND), 0, vec![0]));
    assert_eq!(get(Place { collection: 1, ..at(9) }, 3, &r[..14]).1, 3);
    assert_eq!(get(Place { collection: 0xFFFF, ..at(9) }, 1, &r[..14]).0, Err(Status::USAGE_NOT_FOUND));
    // The checks and their order; the list is cleared, the length kept.
    assert_eq!(get(at(9), 1, &r), (Err(Status::INVALID_REPORT_LENGTH), 1, vec![0]));
    assert_eq!(get(Place { kind: 3, ..at(9) }, 1, &r), (Err(Status::INVALID_REPORT_TYPE), 1, vec![0]));
    assert_eq!(get(Place { kind: 1, ..at(9) }, 1, &r[..14]).0, Err(Status::INVALID_REPORT_LENGTH));
    assert_eq!(get(Place { kind: 1, ..at(9) }, 1, &[]).0, Err(Status::REPORT_DOES_NOT_EXIST));
    r[0] = 1;
    assert_eq!(get(at(9), 1, &r[..14]), (Err(Status::INCOMPATIBLE_REPORT_ID), 0, vec![0]));

    let mut r = [0; 14];
    r[1] = 3;
    r[9..14].copy_from_slice(&[0xF1, 1, 2, 0xF1, 0]);
    let mut list = [UsageAndPage { usage: 7, page: 7 }; 8];
    let mut length = 8;
    assert_eq!(p.get_usages_ex(at(0), &mut list, &mut length, &r), Ok(()));
    let found: Vec<_> = list.iter().map(|u| (u.page, u.usage)).collect();
    assert_eq!((length, found), (3, vec![(9, 1), (9, 2), (0xFF00, 0xF1), (0, 0), (7, 7), (7, 7), (7, 7), (7, 7)]));
}

#[test]
fn a_mouse_is_written_as_on_windows() {
    let block = mouse();
    let p = open(&block);
    let mut r = [0; 14];
    let mut change = |on, page, list: &[u16]| {
        let mut length = list.len() as u32;
        let result = p.change_usages(on, at(page), list, &mut length, &mut r);
        (result, length, [r[1], r[2]], [r[9], r[10], r[11], r[12], r[13]])
    };
    assert_eq!(change(true, 9, &[1, 16, 2]), (Ok(()), 3, [3, 0x80], [0; 5]));
    assert_eq!(change(true, 9, &[1]), (Ok(()), 1, [3, 0x80], [0; 5]));
    assert_eq!(change(true, 9, &[3, 17, 4]), (Err(Status::USAGE_NOT_FOUND), 1, [7, 0x80], [0; 5]));
    assert_eq!(change(true, 9, &[0]), (Ok(()), 1, [7, 0x80], [0; 5]));
    assert_eq!(change(true, 0xFF00, &[0xF1; 3]), (Ok(()), 3, [7, 0x80], [1, 1, 1, 0, 0]));
    assert_eq!(change(true, 0xFF00, &[0xF1; 3]), (Err(Status::BUFFER_TOO_SMALL), 2, [7, 0x80], [1; 5]));
    assert_eq!(change(false, 0xFF00, &[0xF1; 2]), (Ok(()), 2, [7, 0x80], [1, 1, 1, 0, 0]));
    assert_eq!(change(false, 9, &[1, 7, 2]), (Err(Status::BUTTON_NOT_PRESSED), 1, [6, 0x80], [1, 1, 1, 0, 0]));
}

#[test]
fn arrays_with_a_report_id() {
    let block = consumer();
    let p = open(&block);
    assert_eq!([0, 1, 2].map(|what| p.count(0, what)), [1, 0, 767]);
    assert_eq!((p.report_bytes(0), p.max_usages(0, 0), p.max_data(0)), (5, 2, 2));
    let read = |r: [u8; 5]| usages(&p, at(0xC), 4, &r);
    assert_eq!(read([3, 0xE9, 0, 0xEA, 0]), (Ok(()), 2, vec![0xE9, 0xEA, 0, 0]));
    assert_eq!(read([3, 0xE9, 0, 0, 3]).1, 1, "0x300 is none of its usages");
    assert_eq!(read([0, 0, 0, 0xFF, 2]).2[0], 0x2FF, "ID 0 fits");
    assert_eq!(read([9, 0xE9, 0, 0, 0]).0, Err(Status::INCOMPATIBLE_REPORT_ID));

    let mut r = [0; 5];
    let mut change = |on, usage| {
        let mut length = 1;
        (p.change_usages(on, at(0xC), &[usage], &mut length, &mut r), r)
    };
    assert_eq!(change(true, 0x300), (Err(Status::USAGE_NOT_FOUND), [0; 5]));
    assert_eq!(change(false, 0xE1), (Err(Status::BUTTON_NOT_PRESSED), [3, 0, 0, 0, 0]));
    assert_eq!(change(true, 0xE9), (Ok(()), [3, 0xE9, 0, 0, 0]));
    assert_eq!(change(true, 0xEA), (Ok(()), [3, 0xE9, 0, 0xEA, 0]));
    assert_eq!(change(true, 0xEB).0, Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(change(false, 0xE9), (Ok(()), [3, 0xEA, 0, 0, 0]));

    let mut r = [0; 5];
    let mut length = 2;
    let both = [Data { index: 232, reserved: 0, value: 1 }, Data { index: 233, reserved: 0, value: 1 }];
    assert_eq!(p.set_data(0, &both, &mut length, &mut r), Ok(()));
    assert_eq!(r, [3, 0xE9, 0, 0xEA, 0]);
}

#[test]
fn an_array_of_single_usages() {
    // Sleep, power, wake: the first usage is the value 1.
    let block = application(1, 0x80, vec![item(0, 2, 1, 0, 1, vec![0x82, 0x81, 0x83], (1, 3))]);
    let p = open(&block);
    let caps: Vec<_> = p.caps(0).map(|c| (c.usages.0, c.indices.0, c.count)).collect();
    assert_eq!(caps, [(0x83, 2, 1), (0x81, 1, 1), (0x82, 0, 1)]);
    let read = |v| usages(&p, at(1), 1, &[0, v]).2[0];
    assert_eq!([0, 1, 2, 3].map(read), [0, 0x82, 0x81, 0x83]);
    assert_eq!((p.max_usages(0, 0), p.max_data(0)), (3, 3));
}

#[test]
fn a_boot_keyboard() {
    let block = application(1, 6, vec![item(0, 1, 8, VARIABLE, 7, (0xE0..=0xE7).collect(), (0, 1)), item(8, 8, 1, 1, 0, vec![], (0, 1)), item(16, 8, 6, 0, 7, (0..=0xFF).collect(), (0, 255))]);
    let p = open(&block);
    assert_eq!(p.report_bytes(0), 9);
    assert_eq!(usages(&p, at(7), 14, &[0, 2, 0xFF, 4, 0, 0x65, 0, 0, 0]), (Ok(()), 3, vec![0xE1, 4, 0x65, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut r = [0; 9];
    let mut length = 3;
    assert_eq!(p.change_usages(true, at(7), &[0xE0, 0x04, 0x05], &mut length, &mut r), Ok(()));
    assert_eq!(r, [0, 1, 0, 4, 5, 0, 0, 0, 0]);
}

#[test]
fn buttons_that_share_a_usage() {
    let block = application(0xFF00, 1, vec![Field { id: 16, ..item(0, 8, 6, 0, 0xFF00, vec![1], (0, 255)) }]);
    let p = open(&block);
    let mut list = [ButtonData { index: 9, on: 9, padding: 9 }; 8];
    let mut length = 8;
    assert_eq!(p.get_button_array(at(0xFF00), 1, &mut list, &mut length, &[16, 0xFF, 0xFF, 0, 0, 0, 0]), Ok(()));
    assert_eq!((length, list[5], list[6]), (6, ButtonData { index: 5, on: 1, padding: 0 }, ButtonData::default()));
    length = 3;
    assert_eq!(p.get_button_array(at(0xFF00), 1, &mut list[..3], &mut length, &[16, 0xFF, 0, 0, 0, 0, 0]), Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(length, 6);
    length = 8;
    assert_eq!(p.get_button_array(at(0xFF00), 2, &mut list, &mut length, &[0; 7]), Err(Status::USAGE_NOT_FOUND));
    assert_eq!(length, 8);
    let mut r = [0; 7];
    let on = |index, on| ButtonData { index, on, padding: 0 };
    assert_eq!(p.set_button_array(at(0xFF00), 1, &[on(0, 1), on(5, 1)], &mut r), Ok(()));
    assert_eq!(p.set_button_array(at(0xFF00), 1, &[on(0, 0), on(3, 1)], &mut r), Ok(()));
    assert_eq!(r, [0, 0x28, 0, 0, 0, 0, 0]);
    assert_eq!(p.set_button_array(at(0xFF00), 1, &[on(7, 1)], &mut r), Err(Status::DATA_INDEX_OUT_OF_RANGE));
    let mouse = mouse();
    assert_eq!(open(&mouse).set_button_array(at(9), 1, &[], &mut [0; 14]), Err(Status::NOT_BUTTON_ARRAY));
}

// ------------------------------------------------------------- values ----

#[test]
fn values_and_their_signs() {
    let block = mouse();
    let p = open(&block);
    let mut r = [0, 0, 0, 0xFE, 0xFF, 0x34, 0x12, 0x80, 0x7F, 0, 0, 0, 0, 0];
    assert_eq!(p.get_value(at(1), 0x30, &r), Ok(0xFFFE));
    assert_eq!(p.get_value(at(1), 0x31, &r), Ok(0x1234));
    assert_eq!(p.get_value(at(9), 1, &r), Err(Status::USAGE_NOT_FOUND));
    let scaled = |usage, r: &[u8]| {
        let mut out = 99;
        (p.get_scaled(at(1), usage, &mut out, r), out)
    };
    assert_eq!(scaled(0x30, &r), (Ok(()), -2));
    assert_eq!(scaled(0x38, &r), (Err(Status::VALUE_OUT_OF_RANGE), 0), "-128 of -127 to 127");
    assert_eq!(scaled(0x99, &r), (Err(Status::USAGE_NOT_FOUND), 99));
    assert_eq!(p.set_value(at(1), 0x38, 0x1FF, &mut r), Ok(()));
    assert_eq!(p.set_value(at(1), 0x30, 0x12345, &mut r), Ok(()));
    assert_eq!(r[3..9], [0x45, 0x23, 0x34, 0x12, 0xFF, 0x7F]);
    assert_eq!(p.set_scaled(at(1), 0x38, -127, &mut r), Ok(()));
    assert_eq!(p.set_scaled(at(1), 0x38, -128, &mut r), Err(Status::VALUE_OUT_OF_RANGE));
    assert_eq!(r[7], 0x81);

    // Windows extends the sign even where the range has none.
    let block = application(1, 5, vec![item(0, 8, 1, VARIABLE, 1, vec![0x30], (0, 255))]);
    let mut out = 9;
    assert_eq!(open(&block).get_scaled(at(1), 0x30, &mut out, &[0, 0x80]), Err(Status::VALUE_OUT_OF_RANGE));
    assert_eq!(open(&block).get_scaled(at(1), 0x30, &mut out, &[0, 0x7F]), Ok(()));
    assert_eq!(out, 127);
}

#[test]
fn physical_ranges_and_null_values() {
    let hat = Field { physical: (0, 315), ..item(0, 4, 1, VARIABLE | NULL, 1, vec![0x39], (0, 7)) };
    let odd = Field { physical: (5, 5), ..item(8, 8, 1, VARIABLE, 1, vec![0x32], (0, 10)) };
    let block = application(1, 5, vec![hat, odd]);
    let p = open(&block);
    let get = |usage, v| {
        let mut out = 9;
        (p.get_scaled(at(1), usage, &mut out, &[0, v, 0]), out)
    };
    assert_eq!([0, 1, 7].map(|v| get(0x39, v)), [(Ok(()), 0), (Ok(()), 45), (Ok(()), 315)]);
    assert_eq!(get(0x39, 8), (Err(Status::NULL), 0));
    assert_eq!(get(0x32, 0).0, Err(Status::BAD_LOG_PHY_VALUES));
    let mut r = [0; 3];
    assert_eq!(p.set_scaled(at(1), 0x39, 90, &mut r), Ok(()));
    assert_eq!(r[1], 2);
    assert_eq!(p.set_scaled(at(1), 0x39, 360, &mut r), Err(Status::NULL));
    assert_eq!(r[1], 8);
    let mut r = [0xCC; 3];
    assert_eq!(p.initialize(0, 0, &mut r), Ok(()));
    assert_eq!(r, [0, 8, 0]);
    assert_eq!(p.initialize(0, 1, &mut r), Err(Status::REPORT_DOES_NOT_EXIST));
    assert_eq!(r, [1, 0, 0]);
    assert_eq!(p.initialize(0, 0, &mut r[..2]), Err(Status::INVALID_REPORT_LENGTH));
}

#[test]
fn values_that_share_a_usage() {
    let block = application(0xFF00, 1, vec![item(0, 8, 4, VARIABLE, 0xFF00, vec![1], (0, 255)), item(32, 8, 1, VARIABLE, 1, vec![0x30], (0, 255)), item(40, 4, 2, VARIABLE, 1, vec![0x31], (0, 15))]);
    let p = open(&block);
    let mut r = [0, 1, 2, 3, 4, 5, 0x76];
    assert_eq!(p.get_value(at(0xFF00), 1, &r), Ok(1));
    let mut out = [0xCC; 6];
    assert_eq!(p.get_value_array(at(0xFF00), 1, &mut out, &r), Ok(()));
    assert_eq!(out, [1, 2, 3, 4, 0xCC, 0xCC]);
    assert_eq!(p.get_value_array(at(0xFF00), 1, &mut out[..3], &r), Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(p.get_value_array(at(1), 0x30, &mut out, &r), Err(Status::NOT_VALUE_ARRAY));
    assert_eq!(p.get_value_array(at(1), 0x31, &mut out, &r), Err(Status::NOT_IMPLEMENTED));
    assert_eq!(p.set_value_array(at(0xFF00), 1, &[9, 8, 7, 6, 5], &mut r), Ok(()));
    assert_eq!(r, [0, 9, 8, 7, 6, 5, 0x76]);
    // Data skips them, and says so when asked to set one.
    let mut data = [Data::default(); 3];
    let mut length = 3;
    assert_eq!(p.get_data(0, &mut data, &mut length, &r), Ok(()));
    assert_eq!((length, data[0].index, data[0].value), (1, 1, 5));
    assert_eq!(p.set_data(0, &[Data::default()], &mut length, &mut r), Err(Status::IS_VALUE_ARRAY));
    assert_eq!(p.max_data(0), 3);
}

#[test]
fn data_of_a_mouse() {
    let block = mouse();
    let p = open(&block);
    let mut r = [0, 5, 0, 0xFE, 0xFF, 0x34, 0x12, 0x80, 0, 1, 1, 0, 0, 0];
    let mut list = [Data { index: 0xCCCC, reserved: 0xCCCC, value: 0xCCCC_CCCC }; 8];
    let mut length = 8;
    assert_eq!(p.get_data(0, &mut list, &mut length, &r), Ok(()));
    let found: Vec<_> = list.iter().take(7).map(|d| (d.index, d.value)).collect();
    assert_eq!(found, [(0, 0xCCCC_CC01), (2, 0xCCCC_CC01), (16, 0x1234), (17, 0xFFFE), (18, 0x80), (19, 0), (0xCCCC, 0xCCCC_CCCC)]);
    assert_eq!((length, list[0].reserved), (6, 0xCCCC));
    assert_eq!(p.get_data(0, &mut list[..3], &mut length, &r), Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(length, 6);

    let mut set = |list: &[(u16, u32)]| {
        let list: Vec<_> = list.iter().map(|&(index, value)| Data { index, reserved: 0, value }).collect();
        let mut length = list.len() as u32;
        (p.set_data(0, &list, &mut length, &mut r), length, [r[1], r[3], r[5]])
    };
    assert_eq!(set(&[(16, 0x5678), (17, 0xFFFF_FFFF)]), (Ok(()), 2, [5, 0xFF, 0x78]));
    assert_eq!(set(&[(0, 0)]), (Ok(()), 1, [4, 0xFF, 0x78]));
    assert_eq!(set(&[(0, 0)]), (Err(Status::BUTTON_NOT_PRESSED), 0, [4, 0xFF, 0x78]));
    assert_eq!(set(&[(5, 0x100)]).0, Err(Status::BUTTON_NOT_PRESSED), "On is one byte");
    assert_eq!(set(&[(1, 1), (21, 0)]), (Err(Status::DATA_INDEX_NOT_FOUND), 1, [6, 0xFF, 0x78]));
    assert_eq!(set(&[(20, 1)]).0, Err(Status::IS_VALUE_ARRAY));
    assert_eq!(set(&[]).0, Err(Status::REPORT_DOES_NOT_EXIST));
}

#[test]
fn several_report_ids() {
    let of = |id| Field { id, ..item(0, 8, 2, VARIABLE, 1, vec![1, 2], (0, 127)) };
    let block = application(1, 0, vec![of(1), of(2), Field { id: 7, ..item(0, 8, 4, VARIABLE, 2, vec![9], (0, 127)) }]);
    let p = open(&block);
    assert_eq!(p.report_bytes(0), 5);
    assert_eq!(p.get_value(at(1), 1, &[2, 3, 4, 0, 0]), Ok(3));
    assert_eq!(p.get_value(at(1), 1, &[7, 3, 4, 0, 0]), Err(Status::INCOMPATIBLE_REPORT_ID));
    let count = |id| {
        let mut length = 0;
        let _ = p.get_data(0, &mut [], &mut length, &[id, 0, 0, 0, 0]);
        length
    };
    assert_eq!([0, 1, 2, 3, 7].map(count), [4, 2, 2, 0, 0]);
    let mut r = [0; 5];
    let mut length = 2;
    let data = [3, 0].map(|index| Data { index, reserved: 0, value: 0x55 });
    assert_eq!(p.set_data(0, &data, &mut length, &mut r), Err(Status::INCOMPATIBLE_REPORT_ID));
    assert_eq!((length, r), (1, [2, 0x55, 0, 0, 0]), "the first one chose the report");
    let ids: Vec<u8> = (0..=255).filter(|&id| p.initialize(0, id, &mut r).is_ok()).collect();
    assert_eq!(ids, [1, 2, 7]);
    // Attributes: none, for every data index there is.
    assert_eq!(p.extended_attributes(0, 4, &mut [1; 12]), Ok(()));
    assert_eq!(p.extended_attributes(0, 4, &mut [1; 8]), Err(Status::BUFFER_TOO_SMALL));
    assert_eq!(p.extended_attributes(0, 5, &mut [1; 12]), Err(Status::DATA_INDEX_NOT_FOUND));
}

// ---------------------------------------------------------- OpOS's pad ----

fn at_rest() -> PadState {
    PadState { time: 0, packet: 0, buttons: 0, left_trigger: 0, right_trigger: 0, left_x: 0, left_y: 0, right_x: 0, right_y: 0 }
}

/// The report as a program has it: with the byte for the ID.
fn seen(state: &PadState) -> Vec<u8> {
    [&[0][..], &pad::report(state)].concat()
}

#[test]
fn a_pad_as_a_hid_device() {
    let block = build(&pad::descriptor(), 0);
    let p = open(&block);
    assert_eq!((p.page(), p.usage()), (1, 5));
    assert_eq!(usize::from(p.report_bytes(0)), pad::REPORT_BYTES + 1);
    assert_eq!([0, 1, 2].map(|what| p.count(0, what)), [1, 6, 16]);
    let axes = |s: &PadState| [0x30, 0x31, 0x33, 0x34, 0x32, 0x39].map(|u| p.get_value(at(1), u, &seen(s)).unwrap());
    assert_eq!(axes(&at_rest()), [32768, 32767, 32768, 32767, 32768, 0]);
    let up = PadState { left_x: 32767, left_y: 32767, right_x: -32768, right_y: -32768, left_trigger: 255, ..at_rest() };
    assert_eq!(axes(&up), [65535, 0, 0, 65535, 65408, 0]);
    assert_eq!(axes(&PadState { right_trigger: 255, ..at_rest() })[4], 128);
    assert_eq!(axes(&PadState { left_trigger: 77, right_trigger: 77, ..at_rest() })[4], 32768);
    // XInput's numbers come back exactly.
    for v in i16::MIN..=i16::MAX {
        let [x, y, ..] = axes(&PadState { left_x: v, left_y: v, ..at_rest() });
        assert_eq!((x as i32 - 32768, 32767 - y as i32), (i32::from(v), i32::from(v)));
    }
}

#[test]
fn a_pads_buttons_and_hat() {
    let block = build(&pad::descriptor(), 0);
    let p = open(&block);
    let pressed = |buttons| usages(&p, at(9), 10, &seen(&PadState { buttons, ..at_rest() })).2;
    for (i, bit) in [0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080].into_iter().enumerate() {
        assert_eq!(pressed(bit)[..2], [i as u16 + 1, 0]);
    }
    assert_eq!(pressed(0xFFFF), (1..=10).collect::<Vec<_>>());
    assert_eq!(pressed(0x040F), [0; 10], "no guide button, no directions");
    let hat = |buttons| p.get_value(at(1), 0x39, &seen(&PadState { buttons, ..at_rest() })).unwrap();
    assert_eq!([1, 9, 8, 10, 2, 6, 4, 5].map(hat), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!([0, 3, 12, 15, 7, 0xFFF0].map(hat), [0, 0, 0, 0, 7, 0]);
}

// ------------------------------------------------------ damaged blocks ----

/// Calls everything on a report of the right length.
fn exercise(p: &Preparsed, fill: u8) {
    for kind in 0..3 {
        let mut r = vec![fill; usize::from(p.report_bytes(kind as usize))];
        let mut length = 0;
        let _ = p.get_data(kind, &mut [Data::default(); 4], &mut length, &r);
        let _ = p.get_usages_ex(Place { kind, page: 0, collection: 0 }, &mut [UsageAndPage::default(); 3], &mut length, &r);
        for c in p.caps(kind as usize).take(64) {
            let place = Place { kind, page: c.page, collection: c.collection };
            for usage in [c.usages.0, c.usages.1] {
                let mut out = 0;
                let _ = p.get_scaled(place, usage, &mut out, &r);
                let _ = p.set_scaled(place, usage, 5, &mut r);
                let _ = p.set_value(place, usage, 5, &mut r);
                let _ = p.get_value_array(place, usage, &mut [0; 64], &r);
                let _ = p.set_value_array(place, usage, &[1; 64], &mut r);
                let _ = p.change_usages(true, place, &[usage], &mut length, &mut r);
                let _ = p.change_usages(false, place, &[usage], &mut length, &mut r);
                let _ = p.set_button_array(place, usage, &[ButtonData::default()], &mut r);
            }
            let _ = p.set_data(kind, &[Data { index: c.indices.1, reserved: 0, value: 1 }], &mut length, &mut r);
            let _ = p.initialize(kind, c.id, &mut r);
        }
        let mut found = 0;
        let filter = Filter { page: 0, collection: 0, usage: 0 };
        let _ = p.field_caps(true, kind, filter, &mut [[0; 72]; 2], &mut found);
        let _ = p.field_caps(false, kind, filter, &mut [[0; 72]; 2], &mut found);
        let _ = (p.max_data(kind), p.max_usages(kind, 0));
    }
    p.get_caps(&mut [0; 64]);
    let _ = p.link_nodes(&mut [[0; 24]; 2], &mut 0);
}

#[test]
fn damaged_blocks_are_refused_or_harmless() {
    for block in [mouse(), consumer(), build(&pad::descriptor(), 0)] {
        for n in 0..block.len() {
            assert!(Preparsed::from_bytes(&block[..n]).is_none(), "cut to {n} bytes");
        }
        exercise(&open(&block), 0xFF);
        // Every byte with several other values, and pairs of random ones.
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % below
        };
        let single = (0..block.len()).flat_map(|i| [0x00, 0x01, 0x7F, 0x80, 0xFF].map(|v| [(i, v); 2]));
        let pairs: Vec<_> = (0..20_000).map(|_| [(); 2].map(|()| (random(block.len()), random(256) as u8))).collect();
        for changes in single.chain(pairs) {
            let mut bad = block.clone();
            changes.iter().for_each(|&(i, v)| bad[i] = v);
            if let Some(p) = Preparsed::from_bytes(&bad) {
                exercise(&p, changes[0].1);
            }
        }
    }
    assert_eq!(Preparsed::size(&[0; HEADER_BYTES]), None);
}

#[test]
fn odd_descriptors_make_sound_blocks() {
    let fields = vec![
        item(0, 0, 4, VARIABLE, 1, vec![1], (0, 1)),
        item(0, 33, 4, VARIABLE, 1, vec![1], (0, 1)),
        item(0, 8, 0, VARIABLE, 1, vec![1], (0, 1)),
        item(0, 8, 3, 0, 1, vec![], (0, 1)),
        item(u32::MAX, 32, u16::MAX, VARIABLE, 1, vec![1], (0, 1)),
        Field { collection: 9, ..item(0, 8, 1, VARIABLE, 1, vec![1], (0, 1)) },
        item(0, 32, 2, VARIABLE, 1, vec![2, 3, 4], (i32::MIN, i32::MAX)),
        item(64, 1, 8, VARIABLE, 9, vec![1, 2, 3, 7, 0xFFFF, 0], (0, 1)),
        item(72, 8, 2, 0, 9, vec![5, 6, 9], (i32::MAX, i32::MIN)),
    ];
    let block = application(1, 5, fields);
    let p = open(&block);
    let usages: Vec<_> = p.caps(0).map(|c| (c.usages, c.count)).collect();
    assert_eq!(usages, [((3, 3), 1), ((2, 2), 1), ((0, 0), 3), ((0xFFFF, 0xFFFF), 1), ((7, 7), 1), ((1, 3), 1), ((9, 9), 1), ((5, 6), 1)]);
    exercise(&p, 0xFF);
    exercise(&p, 0x01);
}

// ---------------------------------------------------- lists, scan codes ----

#[test]
fn differences_of_usage_lists() {
    let difference = |a: [u16; 3], b: [u16; 3]| {
        let (mut gone, mut new) = ([9; 3], [9; 3]);
        usage_list_difference(&a, &b, &mut gone, &mut new);
        (gone, new)
    };
    assert_eq!(difference([1, 2, 3], [2, 3, 4]), ([1, 0, 0], [4, 0, 0]));
    assert_eq!(difference([1, 0, 3], [3, 0, 1]), ([1, 0, 0], [3, 0, 0]));
    assert_eq!(difference([1, 1, 2], [1, 3, 3]), ([2, 0, 0], [3, 3, 0]));
}

#[test]
fn scan_codes() {
    let run = |usages: &[u16], make, mut state: u32| {
        let mut sent = Vec::new();
        let result = translate(usages, make, &mut state, |c| sent.push(c.to_vec()));
        (result, state, sent)
    };
    assert_eq!(run(&[4, 5, 0, 6], true, 0), (Ok(()), 0, vec![vec![0x1E], vec![0x30]]));
    assert_eq!(run(&[4, 0xFF, 5], true, 0), (Err(Status::I8042_TRANS_UNKNOWN), 0, vec![vec![0x1E]]));
    assert_eq!(run(&[0x4F], false, 0), (Ok(()), 0, vec![vec![0xE0, 0xCD]]));
    assert_eq!(run(&[0x4F], true, 0x400).2, [[0xE0, 0x2A], [0xE0, 0x4D]]);
    assert_eq!(run(&[0x4F], false, 0x400).2, [[0xE0, 0xCD], [0xE0, 0xAA]]);
    assert_eq!(run(&[0x46], true, 0).2, [[0xE0, 0x2A], [0xE0, 0x37]]);
    assert_eq!(run(&[0x46], true, 0x20).2, [[0xE0, 0x37]]);
    assert_eq!(run(&[0x46], false, 0x44).2, [[0xD4]]);
    assert_eq!(run(&[0x48], false, 0).2, [[0xE1, 0x9D, 0xC5]]);
    assert_eq!(run(&[0x48], true, 0x10).2, [[0xE0, 0x46]]);
    assert_eq!(run(&[0x90], false, 0).2, [[0xE1, 0xF2]]);
    // A lock changes when its key goes down, once however long it is held.
    assert_eq!(run(&[0x39], true, 0).1, 0x0100_0100);
    assert_eq!(run(&[0x39], true, 0x0100_0100).1, 0x0100_0100);
    assert_eq!(run(&[0x39], false, 0x0100_0100).1, 0x100);
    assert_eq!(run(&[0x39], true, 0x100).1, 0x0100_0000);
    assert_eq!(run(&[0xE1], true, 0).1, 2);
    assert_eq!(run(&[0xE7], false, 0xFF).1, 0x7F);
}
