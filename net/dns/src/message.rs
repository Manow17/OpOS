//! DNS messages (RFC 1035 4.1), AAAA records (RFC 3596) and EDNS(0)'s OPT
//! record (RFC 6891).
//!
//! [`Message::parse`] takes its input as hostile: every length is checked
//! before it is used, names are read as [`Name::read`] reads them, at most
//! [`MAX_RECORDS`] records of a section are kept (the rest are walked over
//! without being kept, each costing at least eleven bytes of the message),
//! a record's data must fill its RDLENGTH exactly for the types whose
//! layout is known, and a message is at most 65,535 bytes. Nothing
//! recurses.

use crate::name::Name;
use alloc::vec::Vec;

/// Why a message (or a name) was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It ends before what it says it holds.
    Truncated,
    EmptyLabel,
    LabelTooLong,
    NameTooLong,
    /// A label type other than a length or a pointer.
    BadLabelType,
    /// A compression pointer that does not go back before what was read.
    BadPointer,
    /// A record's data that does not fit its type or its length.
    BadRecord,
    /// Bytes after the last record, or a second OPT record.
    Malformed,
    /// Longer than any message may be.
    TooLong,
}

/// Records kept per section.
pub const MAX_RECORDS: usize = 64;
/// The largest message (TCP's length prefix).
pub const MAX_MESSAGE: usize = 65_535;
/// What a query over UDP may be answered with without EDNS(0).
pub const UDP_PLAIN: usize = 512;
/// The UDP payload size OpOS advertises with EDNS(0) (the size the DNS
/// community settled on in 2020, to avoid fragments).
pub const EDNS_SIZE: u16 = 1232;

pub mod rtype {
    pub const A: u16 = 1;
    pub const NS: u16 = 2;
    pub const CNAME: u16 = 5;
    pub const SOA: u16 = 6;
    pub const PTR: u16 = 12;
    pub const MX: u16 = 15;
    pub const TXT: u16 = 16;
    pub const AAAA: u16 = 28;
    pub const SRV: u16 = 33;
    pub const OPT: u16 = 41;
    pub const ANY: u16 = 255;
}

pub const CLASS_IN: u16 = 1;

pub mod rcode {
    pub const NOERROR: u16 = 0;
    pub const FORMERR: u16 = 1;
    pub const SERVFAIL: u16 = 2;
    pub const NXDOMAIN: u16 = 3;
    pub const NOTIMP: u16 = 4;
    pub const REFUSED: u16 = 5;
}

/// The header's flags (RFC 1035 4.1.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub id: u16,
    /// A response.
    pub qr: bool,
    pub opcode: u8,
    /// Authoritative answer.
    pub aa: bool,
    /// Truncated.
    pub tc: bool,
    /// Recursion desired.
    pub rd: bool,
    /// Recursion available.
    pub ra: bool,
    /// Authentic data (RFC 4035).
    pub ad: bool,
    /// Checking disabled.
    pub cd: bool,
    /// The low four bits of the response code (EDNS(0) adds eight more).
    pub rcode: u8,
}

impl Header {
    fn flags(&self) -> u16 {
        (u16::from(self.qr) << 15)
            | (u16::from(self.opcode & 0xF) << 11)
            | (u16::from(self.aa) << 10)
            | (u16::from(self.tc) << 9)
            | (u16::from(self.rd) << 8)
            | (u16::from(self.ra) << 7)
            | (u16::from(self.ad) << 5)
            | (u16::from(self.cd) << 4)
            | u16::from(self.rcode & 0xF)
    }

    fn from_flags(id: u16, f: u16) -> Header {
        Header {
            id,
            qr: f & 0x8000 != 0,
            opcode: ((f >> 11) & 0xF) as u8,
            aa: f & 0x400 != 0,
            tc: f & 0x200 != 0,
            rd: f & 0x100 != 0,
            ra: f & 0x80 != 0,
            ad: f & 0x20 != 0,
            cd: f & 0x10 != 0,
            rcode: (f & 0xF) as u8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub name: Name,
    pub qtype: u16,
    pub qclass: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Soa {
    pub mname: Name,
    pub rname: Name,
    pub serial: u32,
    pub refresh: u32,
    pub retry: u32,
    pub expire: u32,
    pub minimum: u32,
}

/// A record's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RData {
    A([u8; 4]),
    Aaaa([u8; 16]),
    Cname(Name),
    Ptr(Name),
    Ns(Name),
    Mx { preference: u16, exchange: Name },
    /// The character-strings.
    Txt(Vec<Vec<u8>>),
    Soa(Soa),
    Srv { priority: u16, weight: u16, port: u16, target: Name },
    /// Any other type, as it came.
    Other(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: Name,
    pub rtype: u16,
    pub class: u16,
    pub ttl: u32,
    pub data: RData,
}

/// What an OPT record says (RFC 6891 6.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edns {
    pub udp_size: u16,
    /// The upper eight bits of the response code.
    pub ext_rcode: u8,
    pub version: u8,
    /// DNSSEC OK.
    pub dnssec_ok: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub header: Header,
    pub questions: Vec<Question>,
    pub answers: Vec<Record>,
    pub authority: Vec<Record>,
    pub additional: Vec<Record>,
    pub edns: Option<Edns>,
    /// Records counted in the header but not kept (beyond
    /// [`MAX_RECORDS`] in a section).
    pub skipped: usize,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, Error> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or(Error::Truncated)
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, Error> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or(Error::Truncated)
}

impl Message {
    /// The full response code (with EDNS(0)'s upper bits).
    pub fn rcode(&self) -> u16 {
        u16::from(self.header.rcode) | self.edns.map_or(0, |e| u16::from(e.ext_rcode) << 4)
    }

    pub fn parse(b: &[u8]) -> Result<Message, Error> {
        if b.len() > MAX_MESSAGE {
            return Err(Error::TooLong);
        }
        let id = u16_at(b, 0)?;
        let header = Header::from_flags(id, u16_at(b, 2)?);
        let counts = [u16_at(b, 4)?, u16_at(b, 6)?, u16_at(b, 8)?, u16_at(b, 10)?];
        let mut m = Message { header, ..Message::default() };
        let mut at = 12;
        // A question takes at least five bytes; more than the message
        // could hold is refused before anything is read.
        if usize::from(counts[0]) * 5 > b.len() - 12 {
            return Err(Error::Truncated);
        }
        for k in 0..usize::from(counts[0]) {
            let (name, next) = Name::read(b, at)?;
            let qtype = u16_at(b, next)?;
            let qclass = u16_at(b, next + 2)?;
            at = next + 4;
            if k < MAX_RECORDS {
                m.questions.push(Question { name, qtype, qclass });
            } else {
                m.skipped += 1;
            }
        }
        for section in 1..4 {
            let n = usize::from(counts[section]);
            if n * 11 > b.len() - at {
                return Err(Error::Truncated);
            }
            for k in 0..n {
                let (rec, next) = read_record(b, at)?;
                at = next;
                if rec.rtype == rtype::OPT {
                    // RFC 6891 6.1.1: one OPT, in the additional section,
                    // owned by the root.
                    if section != 3 || m.edns.is_some() || !rec.name.is_root() {
                        return Err(Error::Malformed);
                    }
                    m.edns = Some(Edns { udp_size: rec.class, ext_rcode: (rec.ttl >> 24) as u8, version: (rec.ttl >> 16) as u8, dnssec_ok: rec.ttl & 0x8000 != 0 });
                    continue;
                }
                let list = match section {
                    1 => &mut m.answers,
                    2 => &mut m.authority,
                    _ => &mut m.additional,
                };
                if k < MAX_RECORDS {
                    list.push(rec);
                } else {
                    m.skipped += 1;
                }
            }
        }
        if at != b.len() {
            return Err(Error::Malformed);
        }
        Ok(m)
    }

    /// The wire form (names compressed).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(512);
        let mut table = Vec::new();
        out.extend_from_slice(&self.header.id.to_be_bytes());
        out.extend_from_slice(&self.header.flags().to_be_bytes());
        let extra = usize::from(self.edns.is_some());
        for n in [self.questions.len(), self.answers.len(), self.authority.len(), self.additional.len() + extra] {
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        for q in &self.questions {
            q.name.write_compressed(&mut out, &mut table);
            out.extend_from_slice(&q.qtype.to_be_bytes());
            out.extend_from_slice(&q.qclass.to_be_bytes());
        }
        for r in self.answers.iter().chain(&self.authority).chain(&self.additional) {
            write_record(&mut out, &mut table, r);
        }
        if let Some(e) = self.edns {
            out.push(0);
            out.extend_from_slice(&rtype::OPT.to_be_bytes());
            out.extend_from_slice(&e.udp_size.to_be_bytes());
            let ttl = (u32::from(e.ext_rcode) << 24) | (u32::from(e.version) << 16) | if e.dnssec_ok { 0x8000 } else { 0 };
            out.extend_from_slice(&ttl.to_be_bytes());
            out.extend_from_slice(&0u16.to_be_bytes());
        }
        out
    }
}

/// A standard query for `name`, `qtype`, class IN, recursion desired;
/// with an OPT record advertising [`EDNS_SIZE`] if `edns`.
pub fn query(id: u16, name: &Name, qtype: u16, edns: bool) -> Vec<u8> {
    let m = Message {
        header: Header { id, rd: true, ..Header::default() },
        questions: alloc::vec![Question { name: name.clone(), qtype, qclass: CLASS_IN }],
        edns: edns.then_some(Edns { udp_size: EDNS_SIZE, ext_rcode: 0, version: 0, dnssec_ok: false }),
        ..Message::default()
    };
    m.encode()
}

fn read_record(b: &[u8], at: usize) -> Result<(Record, usize), Error> {
    let (name, next) = Name::read(b, at)?;
    let rtype = u16_at(b, next)?;
    let class = u16_at(b, next + 2)?;
    let ttl = u32_at(b, next + 4)?;
    let len = usize::from(u16_at(b, next + 8)?);
    let start = next + 10;
    let end = start + len;
    let rdata = b.get(start..end).ok_or(Error::Truncated)?;
    // A name inside the data: read from the whole message (it may point
    // back), and it must end inside the data.
    let name_in = |from: usize| -> Result<(Name, usize), Error> {
        if from >= end {
            return Err(Error::BadRecord);
        }
        let (n, after) = Name::read(&b[..end], from).map_err(|e| if e == Error::Truncated { Error::BadRecord } else { e })?;
        Ok((n, after))
    };
    let whole = |after: usize| if after == end { Ok(()) } else { Err(Error::BadRecord) };
    let data = match rtype {
        rtype::A => RData::A(rdata.try_into().map_err(|_| Error::BadRecord)?),
        rtype::AAAA => RData::Aaaa(rdata.try_into().map_err(|_| Error::BadRecord)?),
        rtype::CNAME | rtype::PTR | rtype::NS => {
            let (n, after) = name_in(start)?;
            whole(after)?;
            match rtype {
                rtype::CNAME => RData::Cname(n),
                rtype::PTR => RData::Ptr(n),
                _ => RData::Ns(n),
            }
        }
        rtype::MX => {
            let preference = u16_at(rdata, 0).map_err(|_| Error::BadRecord)?;
            let (exchange, after) = name_in(start + 2)?;
            whole(after)?;
            RData::Mx { preference, exchange }
        }
        rtype::SRV => {
            let v = |k: usize| u16_at(rdata, k).map_err(|_| Error::BadRecord);
            let (priority, weight, port) = (v(0)?, v(2)?, v(4)?);
            let (target, after) = name_in(start + 6)?;
            whole(after)?;
            RData::Srv { priority, weight, port, target }
        }
        rtype::SOA => {
            let (mname, a1) = name_in(start)?;
            let (rname, a2) = name_in(a1)?;
            let v = |k: usize| u32_at(&b[..end], a2 + k).map_err(|_| Error::BadRecord);
            let soa = Soa { mname, rname, serial: v(0)?, refresh: v(4)?, retry: v(8)?, expire: v(12)?, minimum: v(16)? };
            whole(a2 + 20)?;
            RData::Soa(soa)
        }
        rtype::TXT => {
            let mut strings = Vec::new();
            let mut k = 0;
            while k < rdata.len() {
                let l = usize::from(rdata[k]);
                let s = rdata.get(k + 1..k + 1 + l).ok_or(Error::BadRecord)?;
                strings.push(s.to_vec());
                k += 1 + l;
            }
            if strings.is_empty() {
                return Err(Error::BadRecord);
            }
            RData::Txt(strings)
        }
        _ => RData::Other(rdata.to_vec()),
    };
    Ok((Record { name, rtype, class, ttl, data }, end))
}

fn write_record(out: &mut Vec<u8>, table: &mut Vec<(usize, Name)>, r: &Record) {
    r.name.write_compressed(out, table);
    out.extend_from_slice(&r.rtype.to_be_bytes());
    out.extend_from_slice(&r.class.to_be_bytes());
    out.extend_from_slice(&r.ttl.to_be_bytes());
    let len_at = out.len();
    out.extend_from_slice(&[0, 0]);
    match &r.data {
        RData::A(a) => out.extend_from_slice(a),
        RData::Aaaa(a) => out.extend_from_slice(a),
        RData::Cname(n) | RData::Ptr(n) | RData::Ns(n) => n.write_compressed(out, table),
        RData::Mx { preference, exchange } => {
            out.extend_from_slice(&preference.to_be_bytes());
            exchange.write_compressed(out, table);
        }
        RData::Srv { priority, weight, port, target } => {
            for v in [priority, weight, port] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            // RFC 2782: the target is not compressed.
            target.write(out);
        }
        RData::Soa(s) => {
            s.mname.write_compressed(out, table);
            s.rname.write_compressed(out, table);
            for v in [s.serial, s.refresh, s.retry, s.expire, s.minimum] {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        RData::Txt(strings) => {
            for s in strings {
                out.push(s.len().min(255) as u8);
                out.extend_from_slice(&s[..s.len().min(255)]);
            }
        }
        RData::Other(d) => out.extend_from_slice(d),
    }
    let len = (out.len() - len_at - 2) as u16;
    out[len_at..len_at + 2].copy_from_slice(&len.to_be_bytes());
}
