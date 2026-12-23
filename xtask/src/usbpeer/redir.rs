//! The packets of QEMU's `usb-redir` device (the USB redirection protocol,
//! version 0.7, from its public description): a header of type, length and
//! id, then the type's fields, all little-endian. The harness is the side
//! that has the USB device ("usb-host"), QEMU the one that shows it to the
//! guest.

use std::io::{self, Read, Write};

pub const HELLO: u32 = 0;
pub const DEVICE_CONNECT: u32 = 1;
pub const DEVICE_DISCONNECT: u32 = 2;
pub const RESET: u32 = 3;
pub const INTERFACE_INFO: u32 = 4;
pub const EP_INFO: u32 = 5;
pub const SET_CONFIGURATION: u32 = 6;
pub const GET_CONFIGURATION: u32 = 7;
pub const CONFIGURATION_STATUS: u32 = 8;
pub const SET_ALT_SETTING: u32 = 9;
pub const GET_ALT_SETTING: u32 = 10;
pub const ALT_SETTING_STATUS: u32 = 11;
pub const CANCEL_DATA_PACKET: u32 = 21;
pub const DEVICE_DISCONNECT_ACK: u32 = 24;
pub const CONTROL_PACKET: u32 = 100;
pub const BULK_PACKET: u32 = 101;

/// How a transfer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Success = 0,
    Cancelled = 1,
    IoError = 3,
    Stall = 4,
}

/// Capabilities the harness has: the device's version in its connect
/// packet, the disconnect's acknowledgement, packet sizes in the endpoint
/// list, 64-bit ids and 32-bit bulk lengths (QEMU refuses devices on xHCI
/// without the last three).
pub const CAPS: u32 = 1 << 1 | 1 << 3 | 1 << 4 | CAP_64BIT_IDS | 1 << 6;
pub const CAP_64BIT_IDS: u32 = 1 << 5;

/// Speeds in the connect packet.
pub const FULL_SPEED: u8 = 1;

/// Endpoint types in the endpoint list.
pub const TYPE_CONTROL: u8 = 0;
pub const TYPE_BULK: u8 = 2;
pub const TYPE_INTERRUPT: u8 = 3;
pub const TYPE_INVALID: u8 = 255;

/// Longest packet body taken from QEMU.
const MAX_BODY: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub kind: u32,
    pub id: u64,
    pub body: Vec<u8>,
}

/// Writes a packet; `wide` once both sides have 64-bit ids.
pub fn write(w: &mut impl Write, wide: bool, kind: u32, id: u64, body: &[u8]) -> io::Result<()> {
    let mut b = Vec::with_capacity(16 + body.len());
    b.extend(kind.to_le_bytes());
    b.extend((body.len() as u32).to_le_bytes());
    if wide {
        b.extend(id.to_le_bytes());
    } else {
        b.extend((id as u32).to_le_bytes());
    }
    b.extend(body);
    w.write_all(&b)
}

pub fn read(r: &mut impl Read, wide: bool) -> io::Result<Packet> {
    let mut h = [0u8; 16];
    r.read_exact(&mut h[..if wide { 16 } else { 12 }])?;
    let u32_at = |o: usize| u32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let len = u32_at(4) as usize;
    if len > MAX_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a packet of {len} bytes")));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    // Without 64-bit ids the header ends after 4 bytes of id (the rest is 0).
    Ok(Packet { kind: u32_at(0), id: u64::from(u32_at(8)) | u64::from(u32_at(12)) << 32, body })
}

/// The hello packet: a version text and the capabilities.
pub fn hello() -> Vec<u8> {
    let mut b = b"OpOS test harness".to_vec();
    b.resize(64, 0);
    b.extend(CAPS.to_le_bytes());
    b
}

/// The capabilities in the other side's hello.
pub fn capabilities(hello: &[u8]) -> u32 {
    hello.get(64..68).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// An endpoint's place in the endpoint list.
pub fn endpoint_index(address: u8) -> usize {
    usize::from(address >> 3 & 0x10 | address & 0x0F)
}

/// A control transfer's fields, in the order of the packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub request: u8,
    pub request_type: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

pub const CONTROL_HEADER: usize = 10;

impl Setup {
    pub fn parse(body: &[u8]) -> Option<Setup> {
        let b = body.get(..CONTROL_HEADER)?;
        let w = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        Some(Setup { request: b[1], request_type: b[2], value: w(4), index: w(6), length: w(8) })
    }

    pub fn is_in(&self) -> bool {
        self.request_type & 0x80 != 0
    }

    /// The packet that answers it: `data` for a transfer to the host, the
    /// length taken for one from it. The endpoint has the direction in it.
    pub fn answer(&self, status: Status, data: &[u8]) -> Vec<u8> {
        let length = if status != Status::Success { 0 } else if self.is_in() { data.len() as u16 } else { self.length };
        let mut b = vec![self.request_type & 0x80, self.request, self.request_type, status as u8];
        for v in [self.value, self.index, length] {
            b.extend(v.to_le_bytes());
        }
        if self.is_in() {
            b.extend(&data[..usize::from(length)]);
        }
        b
    }
}

pub const BULK_HEADER: usize = 10;

/// The answer to a bulk transfer whose header `h` is: `data` for one to
/// the host, the length taken for one from it.
pub fn bulk_answer(h: &[u8], status: Status, data: &[u8]) -> Vec<u8> {
    let mut b = h[..BULK_HEADER].to_vec();
    b[1] = status as u8;
    if status != Status::Success || b[0] & 0x80 != 0 {
        let n = (data.len() as u32).to_le_bytes();
        b[2..4].copy_from_slice(&n[..2]);
        b[8..10].copy_from_slice(&n[2..]);
        b.extend(data);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_have_the_protocols_layout() {
        let mut b = Vec::new();
        write(&mut b, false, DEVICE_DISCONNECT, 7, &[]).unwrap();
        write(&mut b, true, BULK_PACKET, 0x1_0000_0002, &[9, 8]).unwrap();
        assert_eq!(b[..12], [2, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(b[12..], [101, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 9, 8]);
        let mut r = &b[..];
        assert_eq!(read(&mut r, false).unwrap(), Packet { kind: DEVICE_DISCONNECT, id: 7, body: vec![] });
        assert_eq!(read(&mut r, true).unwrap().id, 0x1_0000_0002);
        assert!(read(&mut r, true).is_err());
        assert!(read(&mut &[1, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0][..], false).is_err());
        assert_eq!((hello().len(), capabilities(&hello()), capabilities(&[0; 64])), (68, CAPS, 0));
        assert_eq!((endpoint_index(0), endpoint_index(0x02), endpoint_index(0x81)), (0, 2, 17));
    }

    #[test]
    fn bulk_transfers_are_answered() {
        let (read, write) = ([0x81, 0, 64, 0, 0, 0, 0, 0, 0, 0], [2, 0, 32, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(bulk_answer(&read, Status::Success, &[7, 8]), [0x81, 0, 2, 0, 0, 0, 0, 0, 0, 0, 7, 8]);
        assert_eq!(bulk_answer(&read, Status::Stall, &[]), [0x81, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(bulk_answer(&write, Status::Success, &[]), write);
        assert_eq!(bulk_answer(&write, Status::Stall, &[]), [2, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn control_transfers_are_answered() {
        let get = Setup::parse(&[0x80, 6, 0x80, 0, 0, 1, 0, 0, 18, 0]).unwrap();
        assert_eq!(get, Setup { request: 6, request_type: 0x80, value: 0x100, index: 0, length: 18 });
        assert_eq!(get.answer(Status::Success, &[1, 2]), [0x80, 6, 0x80, 0, 0, 1, 0, 0, 2, 0, 1, 2]);
        assert_eq!(get.answer(Status::Stall, &[1, 2]), [0x80, 6, 0x80, 4, 0, 1, 0, 0, 0, 0]);
        let set = Setup::parse(&[0, 9, 0x21, 0, 5, 2, 0, 0, 3, 0, 5, 1, 2]).unwrap();
        assert_eq!(set.answer(Status::Success, &[]), [0, 9, 0x21, 0, 5, 2, 0, 0, 3, 0]);
        assert_eq!(Setup::parse(&[0; 9]), None);
    }
}
