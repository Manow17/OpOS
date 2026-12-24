//! A stage's program out of memory, and the registers a thread starts with.

use crate::lock::Lock;
use crate::memory::Memory;
use crate::message::{Seat, World};
use crate::state::surface::bits;
use crate::unit::{INSTRUCTION, Registers, Stop, Thread};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::Error;
use opos_xe_isa::{Desc, Instr, Opcode, REGISTERS, decode};

/// Instructions a program may have.
const LONGEST: usize = 1 << 18;

/// The colours' unit, and the kind of its messages that writes.
const TARGETS: u8 = 5;
const WRITE: u32 = 0xc;

/// What a register holds that nobody wrote: no address, and no number a
/// picture could hide.
const NOTHING: u8 = 0xcd;

/// A program: every instruction that can be reached from its start.
pub struct Kernel {
    code: BTreeMap<u32, Result<Instr, Error>>,
    /// The targets it writes: their number and their binding table's entry.
    pub targets: Vec<(usize, u32)>,
    /// It may leave something behind but what it gives the next stage.
    pub effects: bool,
}

impl Kernel {
    pub fn load(memory: &Memory, start: u64) -> Result<Kernel, Error> {
        let mut kernel = Kernel { code: BTreeMap::new(), targets: Vec::new(), effects: false };
        let mut open = Vec::from([0]);
        while let Some(at) = open.pop() {
            if kernel.code.contains_key(&at) {
                continue;
            }
            if kernel.code.len() == LONGEST {
                return Err(Error::Invalid("a program without an end"));
            }
            let mut bytes = [0; INSTRUCTION as usize];
            memory.read(start + u64::from(at), &mut bytes);
            let i = decode(&bytes);
            kernel.code.insert(at, i);
            // What cannot be decoded is an error once a thread comes by.
            let Ok(i) = i else { continue };
            open.extend(i.jump.iter().filter(|by| **by != 0).filter_map(|by| at.checked_add_signed(*by)));
            let last = i.message.is_some_and(|m| m.end) || i.op == Opcode::Ret || i.op == Opcode::Jmpi && i.predicate.is_none();
            if !last {
                open.push(at + INSTRUCTION);
            }
            kernel.note(&i)?;
        }
        Ok(kernel)
    }

    /// Remembers which targets a message writes.
    fn note(&mut self, i: &Instr) -> Result<(), Error> {
        let Some(m) = i.message else { return Ok(()) };
        self.effects |= matches!(m.unit, 9 | 10 | 12);
        if m.unit != TARGETS {
            return Ok(());
        }
        let (Desc::Imm(descriptor), Desc::Imm(extended)) = (m.descriptor, m.extended) else { return Err(Error::Unsupported) };
        if bits(descriptor, 17, 14) != WRITE || bits(extended, 20, 20) == 1 {
            return Ok(());
        }
        let new = (bits(extended, 14, 12) as usize, bits(descriptor, 7, 0));
        match self.targets.iter().find(|(index, _)| *index == new.0) {
            Some(old) if *old != new => return Err(Error::Invalid("two surfaces for one target")),
            Some(_) => {}
            None => self.targets.push(new),
        }
        Ok(())
    }

    /// Runs a thread until it ends or waits at a barrier.
    pub fn run(&self, thread: &mut Thread, world: &World, seat: &mut Seat, registers: &mut Registers) -> Result<Stop, Error> {
        let code = |at| self.code.get(&at).copied().unwrap_or(Err(Error::Invalid("a jump that its code does not show")));
        thread.run(&code, registers, &mut |i, words, registers, lanes| world.send(seat, i, words, registers, lanes))
    }
}

/// A thread's first registers, filled one after another.
pub struct Payload {
    pub registers: Registers,
    next: usize,
}

impl Payload {
    pub fn new() -> Payload {
        Payload { registers: [[NOTHING; 32]; REGISTERS as usize], next: 0 }
    }

    /// The next register.
    pub fn push(&mut self, words: [u32; 8]) -> Result<(), Error> {
        let to = self.registers.get_mut(self.next).ok_or(Error::Invalid("more for a thread than it has registers"))?;
        for (to, word) in to.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        self.next += 1;
        Ok(())
    }

    pub fn extend(&mut self, registers: &[[u32; 8]]) -> Result<(), Error> {
        registers.iter().try_for_each(|r| self.push(*r))
    }

    /// Goes on at the register the state names.
    pub fn skip_to(&mut self, register: u32) -> Result<(), Error> {
        if (register as usize) < self.next {
            return Err(Error::Invalid("a thread's data would begin inside what it always gets"));
        }
        self.next = register as usize;
        Ok(())
    }
}

/// Registers full of memory.
pub fn read_registers(memory: &Memory, address: u64, count: u32) -> Vec<[u32; 8]> {
    (0..u64::from(count)).map(|n| memory.words(address + n * 32)).collect()
}

/// A stage's scratch memory: a part for each thread that runs.
pub struct Scratch {
    base: u32,
    size: u32,
    /// The threads of a group, whose parts lie beside each other.
    group: u32,
    free: Lock<Vec<u32>>,
}

impl Scratch {
    /// From the state's word: bits 31 to 10 the place, 3 to 0 the size.
    /// `threads` at once at most, by the state; `crew` of ours run a group each,
    /// with the highest numbers there are: that is how far the memory reaches.
    pub fn new(word: u32, threads: u32, group: u32, crew: usize) -> Scratch {
        let groups = (threads / group).max(1);
        let first = groups.saturating_sub(crew.max(1) as u32);
        Scratch { base: word & !1023, size: bits(word, 3, 0), group, free: Lock::new((first..groups).collect()) }
    }

    /// Runs `work` with a part for each thread of a group: what a thread's
    /// word 3 says of the size, and its word 5.
    pub fn with<R>(&self, work: impl FnOnce(u32, &dyn Fn(u32) -> u32) -> R) -> R {
        let own = loop {
            if let Some(own) = self.free.with(Vec::pop) {
                break own;
            }
            core::hint::spin_loop();
        };
        let place = |thread| {
            let number = own * self.group + thread;
            self.base.wrapping_add(number << (10 + self.size)) | number & 1023
        };
        let result = work(self.size, &place);
        self.free.with(|free| free.push(own));
        result
    }
}

/// The first error of many threads. The ones after it need not run.
pub struct Fault {
    first: Lock<Option<Error>>,
    any: AtomicBool,
}

impl Fault {
    pub fn new() -> Fault {
        Fault { first: Lock::new(None), any: AtomicBool::new(false) }
    }

    /// Does `work` unless something went wrong already.
    pub fn watch(&self, work: impl FnOnce() -> Result<(), Error>) {
        if self.any.load(Ordering::Relaxed) {
            return;
        }
        if let Err(e) = work() {
            self.first.with(|first| *first = first.or(Some(e)));
            self.any.store(true, Ordering::Relaxed);
        }
    }

    pub fn check(&self) -> Result<(), Error> {
        self.first.with(|first| first.map_or(Ok(()), Err))
    }
}
