//! The container of LLVM's bitcode: a stream of bits holding blocks and
//! records, some of them written through abbreviations. After LLVM's document
//! "LLVM Bitcode File Format".

use crate::Bad;
use alloc::rc::Rc;
use alloc::vec::Vec;

type Result<T> = core::result::Result<T, Bad>;

/// One operand of an abbreviation. An array takes the operand behind it as
/// its element.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Literal(u64),
    Fixed(u32),
    Vbr(u32),
    Array,
    Char6,
    Blob,
}

type Abbreviation = Rc<[Part]>;

struct Frame {
    width: u32, // bits of an abbreviation's number
    known: Vec<Abbreviation>,
    end: u64, // bits
}

/// What comes next in a block.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    /// The block ended.
    End,
    /// One inside it began; go on reading it, or `skip` it.
    Block(u32),
    /// Its operands are in `Stream::record`.
    Record(u32),
}

const BLOCKINFO: u32 = 0;
/// Deeper than any module goes.
const DEPTH: usize = 16;

pub struct Stream<'a> {
    data: &'a [u8],
    at: u64,
    frames: Vec<Frame>,
    info: Vec<(u32, Abbreviation)>, // of blocks to come, by their number
    pub record: Vec<u64>,
}

impl<'a> Stream<'a> {
    /// `data` begins with the magic number.
    pub fn new(data: &'a [u8]) -> Result<Stream<'a>> {
        if data.get(..4) != Some(b"BC\xc0\xde") {
            return Err("no bitcode");
        }
        let end = data.len() as u64 * 8;
        Ok(Stream { data, at: 32, frames: alloc::vec![Frame { width: 2, known: Vec::new(), end }], info: Vec::new(), record: Vec::new() })
    }

    fn end(&self) -> u64 {
        self.data.len() as u64 * 8
    }

    /// Up to 64 bits.
    fn bits(&mut self, n: u32) -> Result<u64> {
        if n == 0 {
            return Ok(0);
        }
        if n > 64 || u64::from(n) > self.end() - self.at {
            return Err("the bitcode ends too early");
        }
        let (byte, shift) = ((self.at / 8) as usize, (self.at % 8) as u32);
        let mut word = [0; 16];
        let have = (self.data.len() - byte).min(9);
        word[..have].copy_from_slice(&self.data[byte..byte + have]);
        self.at += u64::from(n);
        Ok((u128::from_le_bytes(word) >> shift) as u64 & (u64::MAX >> (64 - n)))
    }

    /// A number in pieces of `n` bits, the top one of each saying that more follow.
    fn vbr(&mut self, n: u32) -> Result<u64> {
        let more = 1 << (n - 1);
        let (mut value, mut shift) = (0u64, 0);
        loop {
            let piece = self.bits(n)?;
            let low = piece & (more - 1);
            if shift >= 64 || low << shift >> shift != low {
                return Err("a number is too long");
            }
            value |= low << shift;
            if piece & more == 0 {
                return Ok(value);
            }
            shift += n - 1;
        }
    }

    fn small(&mut self, n: u32) -> Result<u32> {
        u32::try_from(self.vbr(n)?).map_err(|_| "a number is too long")
    }

    fn align(&mut self) -> Result<()> {
        self.at = self.at.next_multiple_of(32);
        if self.at > self.end() { Err("the bitcode ends too early") } else { Ok(()) }
    }

    /// The next item of the innermost block.
    pub fn next(&mut self) -> Result<Item> {
        loop {
            let width = self.frames.last().ok_or("the bitcode ends too early")?.width;
            // Outside of all blocks: the end of the data, or less than a word.
            if self.frames.len() == 1 && self.end() - self.at < 32 {
                return Ok(Item::End);
            }
            let number = self.bits(width)?;
            match number {
                0 => {
                    if self.frames.len() == 1 {
                        return Err("a block ends that never began");
                    }
                    self.align()?;
                    self.frames.pop();
                    return Ok(Item::End);
                }
                1 => {
                    let id = self.enter()?;
                    if id != BLOCKINFO {
                        return Ok(Item::Block(id));
                    }
                    self.info()?;
                }
                2 => {
                    let new = self.abbreviation()?;
                    self.frames.last_mut().ok_or("no block")?.known.push(new);
                }
                3 => {
                    let code = self.small(6)?;
                    let count = self.vbr(6)?;
                    if count > (self.end() - self.at) / 6 {
                        return Err("a record is too long");
                    }
                    self.record.clear();
                    for _ in 0..count {
                        let v = self.vbr(6)?;
                        self.record.push(v);
                    }
                    return Ok(Item::Record(code));
                }
                n => {
                    let how = self.frames.last().and_then(|f| f.known.get(n as usize - 4)).ok_or("no such abbreviation")?.clone();
                    return self.abbreviated(&how).map(Item::Record);
                }
            }
        }
    }

    /// Goes on behind the block that `next` just entered.
    pub fn skip(&mut self) {
        if self.frames.len() > 1
            && let Some(frame) = self.frames.pop()
        {
            self.at = frame.end;
        }
    }

    fn enter(&mut self) -> Result<u32> {
        let (id, width) = (self.small(8)?, self.small(4)?);
        self.align()?;
        let words = self.bits(32)?;
        let end = self.at + words * 32;
        if !(2..=32).contains(&width) || end > self.end() || self.frames.len() >= DEPTH {
            return Err("a block's size is wrong");
        }
        let known = self.info.iter().filter(|(of, _)| *of == id).map(|(_, a)| a.clone()).collect();
        self.frames.push(Frame { width, known, end });
        Ok(id)
    }

    /// Abbreviations for blocks to come.
    fn info(&mut self) -> Result<()> {
        const SET_BLOCK: u64 = 1;
        let mut of = None;
        loop {
            let width = self.frames.last().map_or(2, |f| f.width);
            match self.bits(width)? {
                0 => {
                    self.align()?;
                    self.frames.pop();
                    return Ok(());
                }
                1 => {
                    self.enter()?;
                    self.skip();
                }
                2 => {
                    let new = self.abbreviation()?;
                    self.info.push((of.ok_or("an abbreviation for no block")?, new));
                }
                3 => {
                    let (code, count) = (self.vbr(6)?, self.vbr(6)?);
                    for i in 0..count {
                        let v = self.vbr(6)?;
                        if code == SET_BLOCK && i == 0 {
                            of = Some(u32::try_from(v).map_err(|_| "no such block")?);
                        }
                    }
                }
                _ => return Err("an abbreviation where there is none"),
            }
        }
    }

    fn abbreviation(&mut self) -> Result<Abbreviation> {
        let count = self.vbr(5)?;
        let mut parts = Vec::new();
        for _ in 0..count {
            parts.push(if self.bits(1)? == 1 {
                Part::Literal(self.vbr(8)?)
            } else {
                match self.bits(3)? {
                    1 => match self.vbr(5)? {
                        0 => Part::Literal(0),
                        n @ 1..=64 => Part::Fixed(n as u32),
                        _ => return Err("a field is too wide"),
                    },
                    2 => match self.vbr(5)? {
                        0 => Part::Literal(0),
                        n @ 2..=32 => Part::Vbr(n as u32),
                        _ => return Err("a field's width is wrong"),
                    },
                    3 => Part::Array,
                    4 => Part::Char6,
                    5 => Part::Blob,
                    _ => return Err("an unknown kind of field"),
                }
            });
        }
        // An array is the last but one, a blob the last; an array's element
        // takes bits, or its length would have no limit.
        for (i, part) in parts.iter().enumerate() {
            let left = parts.len() - 1 - i;
            let good = match part {
                Part::Array => left == 1 && matches!(parts[i + 1], Part::Fixed(_) | Part::Vbr(_) | Part::Char6),
                Part::Blob => left == 0 && i > 0,
                _ => true,
            };
            if !good {
                return Err("an abbreviation has its parts in a wrong order");
            }
        }
        if parts.is_empty() || matches!(parts[0], Part::Array | Part::Blob) { Err("an abbreviation has no code") } else { Ok(parts.into()) }
    }

    fn field(&mut self, part: Part) -> Result<u64> {
        const CHAR6: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._";
        match part {
            Part::Literal(v) => Ok(v),
            Part::Fixed(n) => self.bits(n),
            Part::Vbr(n) => self.vbr(n),
            Part::Char6 => Ok(u64::from(CHAR6[self.bits(6)? as usize])),
            Part::Array | Part::Blob => Err("a field in a wrong place"),
        }
    }

    fn abbreviated(&mut self, how: &[Part]) -> Result<u32> {
        self.record.clear();
        let code = u32::try_from(self.field(how[0])?).map_err(|_| "an unknown record")?;
        for (i, &part) in how.iter().enumerate().skip(1) {
            match part {
                Part::Array => {
                    let count = self.vbr(6)?;
                    if count > self.end() - self.at {
                        return Err("a record is too long");
                    }
                    for _ in 0..count {
                        let v = self.field(how[i + 1])?;
                        self.record.push(v);
                    }
                    break;
                }
                Part::Blob => {
                    let count = self.vbr(6)?;
                    self.align()?;
                    if count > (self.end() - self.at) / 8 {
                        return Err("a record is too long");
                    }
                    let from = (self.at / 8) as usize;
                    self.record.extend(self.data[from..from + count as usize].iter().map(|&b| u64::from(b)));
                    self.at += count * 8;
                    self.align()?;
                }
                _ => {
                    let v = self.field(part)?;
                    self.record.push(v);
                }
            }
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes what the reader reads.
    struct Pen(Vec<bool>);

    impl Pen {
        fn new() -> Pen {
            let mut p = Pen(Vec::new());
            b"BC\xc0\xde".iter().for_each(|&b| p.fixed(b.into(), 8));
            p
        }

        fn fixed(&mut self, v: u64, n: u32) {
            self.0.extend((0..n).map(|i| v >> i & 1 == 1));
        }

        fn vbr(&mut self, mut v: u64, n: u32) {
            let more = 1 << (n - 1);
            while v >= more {
                self.fixed(v & (more - 1) | more, n);
                v >>= n - 1;
            }
            self.fixed(v, n);
        }

        fn align(&mut self) {
            self.0.resize(self.0.len().next_multiple_of(32), false);
        }

        fn enter(&mut self, outer: u32, id: u64, width: u32) -> usize {
            self.fixed(1, outer);
            self.vbr(id, 8);
            self.vbr(width.into(), 4);
            self.align();
            self.fixed(0, 32);
            self.0.len()
        }

        fn leave(&mut self, width: u32, from: usize) {
            self.fixed(0, width);
            self.align();
            let words = (self.0.len() - from) / 32;
            (0..32).for_each(|i| self.0[from - 32 + i] = words >> i & 1 == 1);
        }

        fn bytes(mut self) -> Vec<u8> {
            self.align();
            self.0.chunks(8).map(|b| b.iter().rev().fold(0, |v, &bit| v << 1 | u8::from(bit))).collect()
        }
    }

    #[test]
    fn blocks_records_and_abbreviations_are_read() {
        let mut p = Pen::new();
        // For blocks of number 9: literal code 7, a fixed field, an array of
        // letters; then in the block itself one with a blob.
        let info = p.enter(2, 0, 2);
        p.fixed(3, 2);
        [1, 1, 9].iter().for_each(|&v| p.vbr(v, 6));
        p.fixed(2, 2);
        p.vbr(4, 5);
        p.fixed(1, 1);
        p.vbr(7, 8);
        p.fixed(0, 1);
        p.fixed(1, 3);
        p.vbr(3, 5);
        p.fixed(0, 1);
        p.fixed(3, 3);
        p.fixed(0, 1);
        p.fixed(4, 3);
        p.leave(2, info);
        let outer = p.enter(2, 9, 3);
        p.fixed(4, 3);
        p.fixed(5, 3);
        p.vbr(3, 6);
        [0, 27, 63].iter().for_each(|&v| p.fixed(v, 6));
        p.fixed(3, 3);
        [12, 2, 1 << 40, u64::MAX].iter().for_each(|&v| p.vbr(v, 6));
        p.fixed(2, 3);
        p.vbr(2, 5);
        p.fixed(1, 1);
        p.vbr(300, 8);
        p.fixed(0, 1);
        p.fixed(5, 3);
        p.fixed(5, 3);
        p.vbr(5, 6);
        p.align();
        b"hello".iter().for_each(|&b| p.fixed(b.into(), 8));
        p.align();
        let inner = p.enter(3, 77, 2);
        p.fixed(3, 2);
        [1, 0].iter().for_each(|&v| p.vbr(v, 6));
        p.leave(2, inner);
        p.leave(3, outer);
        let bytes = p.bytes();
        let mut s = Stream::new(&bytes).unwrap();
        assert_eq!(s.next(), Ok(Item::Block(9)));
        assert_eq!((s.next(), &s.record[..]), (Ok(Item::Record(7)), &[5, b'a'.into(), b'B'.into(), b'_'.into()][..]));
        assert_eq!((s.next(), &s.record[..]), (Ok(Item::Record(12)), &[1 << 40, u64::MAX][..]));
        assert_eq!((s.next(), &s.record[..]), (Ok(Item::Record(300)), &b"hello".map(u64::from)[..]));
        assert_eq!((s.next(), s.frames.len()), (Ok(Item::Block(77)), 3));
        s.skip();
        assert_eq!(s.next(), Ok(Item::End));
        assert_eq!(s.next(), Ok(Item::End));
        // Cut anywhere it ends or says why not.
        for n in 0..bytes.len() {
            let Ok(mut s) = Stream::new(&bytes[..n]) else { continue };
            for _ in 0..100 {
                match s.next() {
                    Err(_) => break,
                    Ok(Item::End) if s.frames.len() == 1 => break,
                    Ok(_) => {}
                }
            }
        }
    }

    #[test]
    fn an_array_of_nothing_is_refused() {
        let mut p = Pen::new();
        let b = p.enter(2, 9, 3);
        p.fixed(2, 3);
        p.vbr(3, 5);
        p.fixed(1, 1);
        p.vbr(1, 8);
        p.fixed(0, 1);
        p.fixed(3, 3);
        p.fixed(0, 1);
        p.fixed(1, 3);
        p.vbr(0, 5);
        p.leave(3, b);
        let bytes = p.bytes();
        let mut s = Stream::new(&bytes).unwrap();
        assert_eq!(s.next(), Ok(Item::Block(9)));
        assert!(s.next().is_err());
    }
}
