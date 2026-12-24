//! The front of an engine: it follows jumps and calls, does what the MI
//! commands say with registers and memory, and hands on the commands that do
//! work. Written from the manual (2a, 8:22 on), without the back end's own
//! ideas of them.

use super::Space;
use opos_winabi::gpu::QUEUE_COPY;
use std::collections::BTreeMap;

/// A command as the engine came to it.
#[derive(Clone, Debug)]
pub struct Told {
    pub address: u64,
    pub words: Vec<u32>,
    /// What draws and walkers read of registers: the predicate, and the
    /// registers of their numbers.
    pub runs: bool,
    pub registers: BTreeMap<u32, u32>,
}

impl Told {
    /// Bits 31:16, which tell commands of the 3D and compute pipes apart.
    pub fn code(&self) -> u32 {
        self.words[0] >> 16
    }

    pub fn is_mi(&self) -> bool {
        self.words[0] >> 29 == 0
    }
}

pub const PRIMITIVE: u32 = 0x7b00;
pub const WALKER: u32 = 0x7105;
pub const PIPE_CONTROL: u32 = 0x7a00;

/// How many words a command has, by its first.
pub fn length(head: u32) -> usize {
    match (head >> 29, head >> 23 & 0x3f) {
        (0, 0..0x10) => 1,
        // The subtype of single words.
        (3, _) if head >> 27 & 3 == 1 => 1,
        (0 | 2 | 3, _) => (head & 0xff) as usize + 2,
        _ => panic!("no command: {head:#x}"),
    }
}

pub struct Stream<'a> {
    space: &'a Space,
    pub registers: BTreeMap<u32, u32>,
    predicate: bool,
    /// What a sample counter and a clock say next.
    pub count: u64,
}

type Seen<'s> = dyn FnMut(&mut Stream, Told) + 's;

impl<'a> Stream<'a> {
    pub fn new(space: &'a Space) -> Stream<'a> {
        Stream { space, registers: BTreeMap::new(), predicate: false, count: 1000 }
    }

    fn register(&self, at: u32) -> u32 {
        self.registers.get(&at).copied().unwrap_or(0)
    }

    fn wide(&self, at: u32) -> u64 {
        u64::from(self.register(at)) | u64::from(self.register(at + 4)) << 32
    }

    fn keep(&mut self, at: u32, value: u64) {
        self.registers.insert(at, value as u32);
        self.registers.insert(at + 4, (value >> 32) as u32);
    }

    /// A counter goes on.
    pub fn add(&mut self, at: u32, by: u64) {
        self.keep(at, self.wide(at) + by);
    }

    /// Runs a batch; each command comes to `seen`, those of the engine's front
    /// before they are done.
    pub fn run(&mut self, queue: u32, start: u64, seen: &mut Seen) {
        let base = if queue == QUEUE_COPY { 0x2_2000 } else { 0x2000 };
        let (mut at, mut back) = (start, Vec::new());
        loop {
            let head = self.space.word(at);
            let words: Vec<u32> = (0..length(head) as u64).map(|i| self.space.word(at + 4 * i)).collect();
            let runs = !matches!(head >> 16, PRIMITIVE | WALKER) || head >> 8 & 1 == 0 || self.predicate;
            let told = Told { address: at, words: words.clone(), runs, registers: self.registers.clone() };
            at += 4 * words.len() as u64;
            seen(self, told);
            let long = |i: usize| u64::from(words[i]) | u64::from(words[i + 1]) << 32;
            match head >> 23 {
                0x0a => match back.pop() {
                    Some(to) => at = to,
                    None => return,
                },
                0x31 => {
                    assert_ne!(head & 1 << 8, 0, "a jump out of the program's memory");
                    let goes = head & 1 << 15 == 0 || self.register(base + 0x41c) & 1 != 0;
                    if goes && head & 1 << 22 != 0 {
                        assert!(back.is_empty(), "three levels");
                        back.push(at);
                    }
                    if goes {
                        at = long(1);
                    }
                }
                0x20 => {
                    self.space.put(long(1), words[3]);
                    if head & 1 << 21 != 0 {
                        self.space.put(long(1) + 4, words[4]);
                    }
                }
                0x22 => _ = self.registers.insert(words[1], words[2]),
                0x29 => _ = self.registers.insert(words[1], self.space.word(long(2))),
                0x2a => _ = self.registers.insert(words[2], self.register(words[1])),
                0x24 => self.space.put(long(2), self.register(words[1])),
                0x2e => self.space.put(long(1), self.space.word(long(3))),
                0x1a => self.math(base + 0x600, &words[1..]),
                0x0c => self.predicated(head),
                0x26 => self.told(head >> 14 & 3, long(1), long(3)),
                _ if head >> 16 == PIPE_CONTROL => self.told(words[1] >> 14 & 3, long(2), long(4)),
                _ => {}
            }
        }
    }

    /// The write after waiting.
    fn told(&mut self, what: u32, to: u64, data: u64) {
        let value = match what {
            0 => return,
            1 => data,
            _ => {
                self.count += 1;
                self.count
            }
        };
        self.space.put(to, value as u32);
        self.space.put(to + 4, (value >> 32) as u32);
    }

    fn math(&mut self, general: u32, words: &[u32]) {
        let (mut a, mut b, mut sum, mut zero) = (0u64, 0u64, 0u64, false);
        for w in words {
            let (code, first, second) = (w >> 20, w >> 10 & 0x3ff, w & 0x3ff);
            match code {
                0x080 | 0x480 => {
                    let v = self.wide(general + 8 * second);
                    *(if first == 0x20 { &mut a } else { &mut b }) = if code == 0x480 { !v } else { v };
                }
                0x100..0x105 => {
                    sum = match code {
                        0x100 => a.wrapping_add(b),
                        0x101 => a.wrapping_sub(b),
                        0x102 => a & b,
                        0x103 => a | b,
                        _ => a ^ b,
                    };
                    zero = sum == 0;
                }
                0x180 | 0x580 => {
                    let v = match second {
                        0x31 => sum,
                        0x32 => if zero { u64::MAX } else { 0 },
                        _ => panic!("no such result: {second:#x}"),
                    };
                    self.keep(general + 8 * first, if code == 0x580 { !v } else { v });
                }
                _ => panic!("no such work: {code:#x}"),
            }
        }
    }

    fn predicated(&mut self, head: u32) {
        let is = match head & 3 {
            0 => true,
            1 => false,
            2 => self.wide(0x2400) == self.wide(0x2408),
            _ => panic!("a comparison nobody uses"),
        };
        let both = match head >> 3 & 3 {
            0 => is,
            1 => is & self.predicate,
            2 => is | self.predicate,
            _ => is ^ self.predicate,
        };
        match head >> 6 & 3 {
            0 => {}
            2 => self.predicate = both,
            3 => self.predicate = !both,
            _ => panic!("a reserved way to load"),
        }
    }
}
