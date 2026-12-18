//! The message parsers' targets: DNS (`opos-dns`: messages, names with
//! their compression, the resolver's reading of an answer), HTTP
//! (`opos-http`: responses fed in pieces), ZIP (`opos-pkg`: archives read
//! and every entry extracted) and inflate (`opos-inflate`: raw DEFLATE
//! and zlib). Each run starts from nothing, so each input's memory is
//! bounded on its own.

use crate::engine::{Memory, Target, bucket, features, variant};
use crate::rng::Rng;
use opos_dns::message::Message;
use opos_dns::name::Name;

fn err_sig<T, E: core::fmt::Debug>(r: &Result<T, E>) -> u64 {
    match r {
        Ok(_) => 1,
        Err(e) => variant(&format!("{e:?}")),
    }
}

// -------------------------------------------------------------- DNS ----

pub struct Dns;

const TYPES: [u16; 9] = [1, 28, 5, 6, 2, 12, 15, 16, 33];

/// A name (its labels, then the root or a pointer to an earlier name);
/// `wild`: sometimes wrong.
fn dns_name(r: &mut Rng, wild: bool, out: &mut Vec<u8>, earlier: &[usize]) {
    for _ in 0..r.below(5) {
        let n = if wild && r.one_in(10) { r.byte() } else { 1 + r.below(12) as u8 };
        out.push(n);
        out.extend((0..n).map(|_| *r.pick(b"abcdefgh-0123.")));
    }
    if !earlier.is_empty() && r.one_in(2) {
        // A compression pointer, backwards (now and then forwards, or to
        // itself).
        let to = if wild && r.one_in(8) { (out.len() + r.below(64)).saturating_sub(32) } else { *r.pick(earlier) };
        out.extend_from_slice(&(0xC000 | (to as u16 & 0x3FFF)).to_be_bytes());
    } else {
        out.push(0);
    }
}

/// A message: a header, questions and records whose names point back at
/// earlier ones. One in three is wild: wrong counts, lengths, label
/// bytes and pointers here and there.
fn gen_dns(r: &mut Rng) -> Vec<u8> {
    let wild = r.one_in(3);
    let mut m = Vec::new();
    m.extend_from_slice(&r.u16().to_be_bytes());
    m.extend_from_slice(&(0x8180u16 | if r.one_in(4) { r.u16() & 0x020F } else { 0 }).to_be_bytes());
    let (qd, an, ns, ar) = (if r.one_in(8) { r.below(3) } else { 1 }, r.size(80), r.below(4), r.below(4));
    for c in [qd, an, ns, ar] {
        let c = if wild && r.one_in(8) { r.edgy(16) as usize } else { c };
        m.extend_from_slice(&(c as u16).to_be_bytes());
    }
    let mut names = Vec::new();
    for _ in 0..qd {
        let at = m.len();
        dns_name(r, wild, &mut m, &names);
        names.push(at);
        m.extend_from_slice(&r.pick(&TYPES).to_be_bytes());
        m.extend_from_slice(&[0, 1]);
    }
    for _ in 0..an + ns + ar {
        let at = m.len();
        dns_name(r, wild, &mut m, &names);
        names.push(at);
        let t = if wild && r.one_in(10) { if r.one_in(2) { 41 } else { r.u16() } } else { *r.pick(&TYPES) };
        m.extend_from_slice(&t.to_be_bytes());
        m.extend_from_slice(&[0, 1]);
        m.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
        let mut data = Vec::new();
        match t {
            1 => data.extend(r.bytes(4)),
            28 => data.extend(r.bytes(16)),
            5 | 2 | 12 => dns_name(r, wild, &mut data, &[]),
            6 => {
                dns_name(r, wild, &mut data, &[]);
                dns_name(r, wild, &mut data, &[]);
                data.extend(r.bytes(20));
            }
            15 => {
                data.extend_from_slice(&[0, 10]);
                dns_name(r, wild, &mut data, &[]);
            }
            33 => {
                data.extend(r.bytes(6));
                dns_name(r, wild, &mut data, &[]);
            }
            16 => {
                for _ in 0..1 + r.below(3) {
                    let n = r.below(40) as u8;
                    data.push(n);
                    data.extend(r.bytes(usize::from(n)));
                }
            }
            _ => data.extend(r.bytes_upto(64)),
        }
        let len = if wild && r.one_in(10) { r.edgy(16) as usize } else { data.len() };
        m.extend_from_slice(&(len as u16).to_be_bytes());
        m.extend_from_slice(&data);
    }
    m
}

impl Target for Dns {
    fn name(&self) -> &'static str {
        "dns"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_dns(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let parsed = Message::parse(input);
        let mut parts = vec![err_sig(&parsed)];
        if let Ok(m) = &parsed {
            parts.push(bucket(m.answers.len()) | bucket(m.authority.len()) << 8 | bucket(m.additional.len()) << 16);
            // What the resolver makes of it, for the question it carries
            // (or another name).
            let q = m.questions.first().map(|q| (q.name.clone(), q.qtype)).unwrap_or((Name::root(), 1));
            for (name, qtype) in [q.clone(), (q.0.clone(), 28), (q.0, 5)] {
                let _ = opos_dns::resolver::answers(m, m.header.id, &name, qtype);
                parts.push(err_sig(&opos_dns::resolver::interpret(m, &name, qtype)));
            }
            let _ = m.encode();
        }
        // A name read at a few places in the message.
        for at in [12usize, input.len() / 2, input.len().saturating_sub(2)] {
            parts.push(err_sig(&Name::read(input, at)));
        }
        features(&parts)
    }

    fn max_input(&self) -> usize {
        65_535
    }

    fn memory(&self) -> Memory {
        // A message of at most 64 KiB, 64 records a section kept.
        Memory::PerInput(2 << 20)
    }
}

// ------------------------------------------------------------- HTTP ----

pub struct Http;

fn gen_http(r: &mut Rng) -> Vec<u8> {
    let mut h = Vec::new();
    // The first byte says how the response is cut into pieces.
    h.push(r.byte());
    // One in three is wild: odd status lines, framing and fields.
    let wild = r.one_in(3);
    let odd = r.u16() % 1000;
    let status = if wild { *r.pick(&[200u16, 100, 101, 204, 304, odd]) } else { *r.pick(&[200u16, 200, 301, 302, 404, 500]) };
    let version = if wild { *r.pick(&["HTTP/1.1", "HTTP/1.0", "HTTP/2", "http/1.1", "HTTP/1.1 "]) } else { *r.pick(&["HTTP/1.1", "HTTP/1.0"]) };
    h.extend_from_slice(format!("{version} {status} Some Reason\r\n").as_bytes());
    let body = r.bytes_upto(5000);
    let chunked = r.one_in(2);
    let mut fields: Vec<String> = Vec::new();
    if chunked {
        let te = if wild { *r.pick(&["Transfer-Encoding: chunked", "Transfer-Encoding: gzip, chunked", "transfer-encoding:  CHUNKED "]) } else { "Transfer-Encoding: chunked" };
        fields.push(te.to_string());
    }
    if !chunked || (wild && r.one_in(6)) {
        let len = match if wild { r.below(6) } else { 5 } {
            0 => format!("{}", r.next()),
            1 => "-1".into(),
            2 => format!("{}, {}", body.len(), body.len()),
            3 => format!("{}", body.len() + r.below(10)),
            _ => format!("{}", body.len()),
        };
        fields.push(format!("Content-Length: {len}"));
    }
    for _ in 0..r.below(6) {
        fields.push(match if wild { r.below(6) } else { [0, 1, 4][r.below(3)] } {
            0 => "Location: /next".into(),
            1 => "Location: http://elsewhere.test/x".into(),
            2 => " folded continuation".into(),
            3 => "Connection: close".into(),
            4 => format!("X-{}: {}", r.u16(), "v".repeat(r.size(300))),
            _ => "Bad Header Without Colon".into(),
        });
    }
    for f in fields {
        h.extend_from_slice(f.as_bytes());
        h.extend_from_slice(if wild && r.one_in(10) { b"\n" } else { b"\r\n" });
    }
    h.extend_from_slice(b"\r\n");
    if chunked {
        let mut at = 0;
        while at < body.len() {
            let n = (1 + r.size(2000)).min(body.len() - at);
            let size = if wild && r.one_in(15) { format!("{:X}", r.next()) } else { format!("{n:x}") };
            let ext = if r.one_in(5) { ";ext=1" } else { "" };
            h.extend_from_slice(format!("{size}{ext}\r\n").as_bytes());
            h.extend_from_slice(&body[at..at + n]);
            h.extend_from_slice(b"\r\n");
            at += n;
        }
        h.extend_from_slice(b"0\r\n");
        if r.one_in(3) {
            h.extend_from_slice(b"Trailer-Field: yes\r\n");
        }
        h.extend_from_slice(b"\r\n");
    } else {
        h.extend_from_slice(&body);
    }
    h
}

impl Target for Http {
    fn name(&self) -> &'static str {
        "http"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_http(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let Some((&cut, rest)) = input.split_first() else { return Vec::new() };
        let mut p = opos_http::Parser::new(opos_http::Limits::with_body(1 << 20));
        let piece = 1 + usize::from(cut);
        let mut fed = Ok(());
        for c in rest.chunks(piece) {
            fed = p.feed(c);
            if fed.is_err() || p.done() {
                break;
            }
        }
        let status = p.status();
        let eof = if fed.is_ok() && !p.done() { err_sig(&p.eof()) } else { 0 };
        let progress = p.progress();
        let fin = p.finish();
        // Redirect targets joined as the client would.
        if let Ok(resp) = &fin {
            if let (Some(l), Ok(base)) = (resp.field("Location"), opos_http::Url::parse("http://h.test:8080/a/b")) {
                let _ = base.join(l);
            }
        }
        features(&[err_sig(&fed), u64::from(status / 100), eof, bucket(progress.0 as usize), err_sig(&fin)])
    }

    fn max_input(&self) -> usize {
        256 * 1024
    }

    fn memory(&self) -> Memory {
        // A 64 KiB head and a body of at most 1 MiB (the limits given),
        // the input itself aside.
        Memory::PerInput(3 << 20)
    }
}

// -------------------------------------------------------------- ZIP ----

pub struct Zip;

/// A ZIP archive of the campaign's own making: local headers, data
/// (stored, or deflated by `opos-pkg`'s compressor), a central directory
/// and its end; sizes, offsets, names and flags sometimes wrong.
fn gen_zip(r: &mut Rng) -> Vec<u8> {
    // One in three is wild: bad names, methods, flags, sizes and offsets.
    let wild = r.one_in(3);
    let names = ["app.exe", "data/readme.txt", "lib/x.dll", "dir/", "same.txt", "a/b/c.txt", "readme", "docs/guide.txt"];
    let bad = ["../evil", "C:/x", "a\\b.txt", "NUL.txt", "SAME.txt", "x/../y", ""];
    let mut out = Vec::new();
    let mut central = Vec::new();
    let n = r.size(12);
    for _ in 0..n {
        let name = if wild && r.one_in(4) {
            r.pick(&bad).to_string()
        } else if wild && r.one_in(6) { String::from_utf8_lossy(&{ let n = r.below(20); r.bytes(n) }).into_owned() } else { format!("{}{}", r.pick(&names), r.below(4)) };
        // Now and then an entry that unpacks to near or past the limit
        // (1 MiB), from a few KiB packed.
        let data = match r.below(40) {
            0 => vec![b'z'; (1 << 20) - 64 + r.below(128)],
            1..=19 => r.bytes_upto(4000),
            _ => b"text that repeats, text that repeats ".repeat(r.size(100)),
        };
        let deflate = r.one_in(2);
        let packed = if deflate { opos_pkg::deflate::compress(&data) } else { data.clone() };
        let crc = opos_inflate::crc::crc32(&data);
        let method: u16 = if wild && r.one_in(6) { r.u16() } else if deflate { 8 } else { 0 };
        let flags: u16 = if wild && r.one_in(6) { r.u16() } else { 0 };
        let fudge = |v: u32, r: &mut Rng| if wild && r.one_in(8) { r.edgy(32) as u32 } else { v };
        let (csize, usize_, crc_w) = (fudge(packed.len() as u32, r), fudge(data.len() as u32, r), fudge(crc, r));
        let offset = fudge(out.len() as u32, r);
        let mut local = vec![0x50, 0x4B, 3, 4, 20, 0];
        local.extend_from_slice(&flags.to_le_bytes());
        local.extend_from_slice(&method.to_le_bytes());
        local.extend_from_slice(&[0, 0, 0, 0]);
        local.extend_from_slice(&crc_w.to_le_bytes());
        local.extend_from_slice(&csize.to_le_bytes());
        local.extend_from_slice(&usize_.to_le_bytes());
        local.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local.extend_from_slice(&[0, 0]);
        local.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&local);
        out.extend_from_slice(&packed);
        let mut c = vec![0x50, 0x4B, 1, 2, 20, 0, 20, 0];
        c.extend_from_slice(&flags.to_le_bytes());
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&[0, 0, 0, 0]);
        c.extend_from_slice(&crc_w.to_le_bytes());
        c.extend_from_slice(&csize.to_le_bytes());
        c.extend_from_slice(&usize_.to_le_bytes());
        c.extend_from_slice(&(name.len() as u16).to_le_bytes());
        c.extend_from_slice(&[0; 8]);
        c.extend_from_slice(&if wild && r.one_in(6) { 0x10u32 << 16 } else { 0 }.to_le_bytes());
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name.as_bytes());
        central.extend_from_slice(&c);
    }
    let cd_at = out.len() as u32;
    out.extend_from_slice(&central);
    let mut end = vec![0x50, 0x4B, 5, 6, 0, 0, 0, 0];
    let count = if wild && r.one_in(6) { r.u16() } else { n as u16 };
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&(if wild && r.one_in(6) { r.u32() } else { cd_at }).to_le_bytes());
    let comment = { let n = if r.one_in(5) { r.size(300) } else { 0 }; r.bytes(n) };
    end.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    end.extend_from_slice(&comment);
    out.extend_from_slice(&end);
    out
}

impl Target for Zip {
    fn name(&self) -> &'static str {
        "zip"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_zip(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let limits = opos_pkg::zip::Limits { entries: 256, entry_size: 1 << 20, total_size: 4 << 20 };
        let a = opos_pkg::zip::read(input, &limits);
        let mut parts = vec![err_sig(&a)];
        if let Ok(a) = &a {
            parts.push(bucket(a.entries.len()));
            for i in 0..a.entries.len() {
                parts.push(err_sig(&a.extract(i)));
                let _ = a.find(&a.entries[i].name);
            }
        }
        features(&parts)
    }

    fn max_input(&self) -> usize {
        512 * 1024
    }

    fn memory(&self) -> Memory {
        // Entries of at most 1 MiB unpacked (one alive at a time) and the
        // directory of at most 256.
        Memory::PerInput(4 << 20)
    }
}

// ---------------------------------------------------------- inflate ----

pub struct Inflate;

/// A DEFLATE stream: blocks stored, with fixed codes (made by
/// `opos-pkg`'s compressor) or with dynamic codes of random lengths;
/// sometimes in a zlib wrapper.
fn gen_inflate(r: &mut Rng) -> Vec<u8> {
    let mut out = vec![if r.one_in(3) { 1 } else { 0 }]; // 1: zlib
    match r.below(4) {
        0 => {
            let data = r.bytes_upto(5000);
            out.extend(opos_pkg::deflate::compress(&data));
        }
        1 => {
            // Stored blocks (LEN and NLEN sometimes not each other's
            // complement).
            for k in 0..1 + r.below(3) {
                let data = r.bytes_upto(2000);
                let last = k == 2 || r.one_in(2);
                out.push(u8::from(last));
                let len = data.len() as u16;
                let nlen = if r.one_in(12) { r.u16() } else { !len };
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&nlen.to_le_bytes());
                out.extend_from_slice(&data);
                if last {
                    break;
                }
            }
        }
        2 => {
            // A dynamic header: HLIT, HDIST, HCLEN and code lengths, any.
            let mut bits = BitWriter::default();
            bits.put(u32::from(r.one_in(2)), 1);
            bits.put(2, 2);
            bits.put(r.below(32) as u32, 5);
            bits.put(r.below(32) as u32, 5);
            bits.put(r.below(16) as u32, 4);
            for _ in 0..19 {
                bits.put(r.below(8) as u32, 3);
            }
            for _ in 0..r.size(400) {
                bits.put(r.u32(), 7);
            }
            out.extend(bits.finish());
        }
        _ => out.extend(r.bytes_upto(2000)),
    }
    if out[0] == 1 {
        let body = out.split_off(1);
        out.extend_from_slice(&[0x78, 0x9C]);
        out.extend(body);
        out.extend(r.bytes(4));
    }
    out
}

#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, v: u32, bits: u32) {
        self.acc |= u64::from(v & ((1 << bits) - 1)) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

impl Target for Inflate {
    fn name(&self) -> &'static str {
        "inflate"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_inflate(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let Some((&kind, src)) = input.split_first() else { return Vec::new() };
        let mut dst = vec![0u8; 64 * 1024];
        let r = if kind & 1 == 1 { opos_inflate::inflate::zlib(src, &mut dst).map(|n| (0, n)) } else { opos_inflate::inflate::inflate(src, &mut dst) };
        features(&[err_sig(&r), r.map_or(0, |(_, n)| bucket(n))])
    }

    fn max_input(&self) -> usize {
        64 * 1024
    }

    fn memory(&self) -> Memory {
        // The output buffer the campaign gives it; inflate itself takes
        // nothing more than its tables.
        Memory::PerInput(64 * 1024 + 16 * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of 2000 generated inputs give each first feature (the
    /// first step's result).
    fn spread(t: &mut dyn Target) -> std::collections::BTreeMap<u64, usize> {
        let mut r = Rng::new(11);
        let mut m = std::collections::BTreeMap::new();
        for _ in 0..2000 {
            let i = t.generate(&mut r);
            *m.entry(t.run(&i)[0]).or_insert(0) += 1;
        }
        m
    }

    #[test]
    fn the_generators_mostly_make_what_the_parsers_take() {
        for t in [&mut Dns as &mut dyn Target, &mut Http, &mut Zip, &mut Inflate] {
            let m = spread(t);
            // Most are taken (so the parsers' later stages are reached),
            // and some are not.
            let ok = m.get(&crate::engine::sig(&[0, 1])).copied().unwrap_or(0);
            assert!((400..1950).contains(&ok), "{}: {ok} of 2000 taken", t.name());
        }
    }
}
