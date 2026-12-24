//! Running commands: where they are read, and what those of the command
//! streamer do. Draws, dispatches and copies change nothing here: whoever
//! gets the packets does their work.

use crate::decode;
use crate::engine::{reg::*, Away, Engine, Level, PRIVILEGE};
use crate::memory::{Fault, Space};
use crate::{irq, rounds, Breach, Bus, Packet};
use alloc::vec::Vec;

/// What a command leaves to do.
enum Then {
    Next,
    /// The place to go on was set.
    Moved,
    /// Not yet: the same command again.
    Wait(Away),
    /// A first level batch ended.
    Ended,
}

enum Stop {
    Fault(Fault),
    Breach(Breach),
    /// The command may not be used here and does nothing.
    Privilege(Breach),
}
impl From<Fault> for Stop {
    fn from(f: Fault) -> Stop {
        Stop::Fault(f)
    }
}
impl From<Breach> for Stop {
    fn from(b: Breach) -> Stop {
        Stop::Breach(b)
    }
}

/// A command's fields by name.
struct Fields<'a>(&'a Packet);
impl Fields<'_> {
    fn get(&self, name: &str) -> u64 {
        self.0.fields.iter().find(|f| f.0 == name).map_or(0, |f| f.1)
    }
    fn on(&self, name: &str) -> bool {
        self.get(name) != 0
    }
    fn breach(&self, place: &'static str, rule: &'static str) -> Breach {
        Breach { name: self.0.name, place, rule, address: self.0.address, value: self.0.words[0] as u64 }
    }
}

/// `a` against `b` by a Compare Operation (2a:975, 2a:1043).
fn compare(operation: u64, a: u32, b: u32) -> bool {
    match operation {
        0 => a > b,
        1 => a >= b,
        2 => a < b,
        3 => a <= b,
        4 => a == b,
        _ => a != b,
    }
}

impl Engine {
    /// Runs up to `budget` commands. Comes back early with the packets of a
    /// batch that ended, or of a part of it that is all the model keeps,
    /// before anything after them is run.
    pub fn run(&mut self, bus: &mut Bus, budget: &mut u64) -> Option<Vec<Packet>> {
        // Others may have written since the last time.
        self.rounds.forget();
        if let Some(running) = &self.running {
            self.rounds.pass(running, self.regs.get(HEAD), self.cache.changes(), budget);
        }
        while *budget > 0 && !self.stopped && !self.halted() {
            if self.running.is_none() && !self.begin(bus) {
                return None;
            }
            *budget -= 1;
            if self.batch().is_none() && self.regs.get(HEAD) & 0x1F_FFFF == self.regs.get(TAIL) {
                self.leave(bus, Away::Complete);
                continue;
            }
            let packet = match self.fetch(bus) {
                Ok(p) => p,
                Err(stop) => {
                    self.stop(bus, stop);
                    return None;
                }
            };
            if bus.hang && packet.name == "MI_BATCH_BUFFER_START" {
                return None;
            }
            // The two commands an engine can stay at, or come back by.
            let again = matches!(packet.name, "MI_BATCH_BUFFER_START" | "MI_SEMAPHORE_WAIT");
            let given = self.one(bus, packet);
            if given.is_some() {
                return given;
            }
            if let Some(running) = self.running.as_ref().filter(|_| again) {
                self.rounds.pass(running, self.regs.get(HEAD), self.cache.changes(), budget);
            }
        }
        None
    }

    fn batch(&self) -> Option<Level> {
        self.running.as_ref()?.batches.last().copied()
    }

    fn stop(&mut self, bus: &mut Bus, stop: Stop) {
        match stop {
            Stop::Fault(fault) => self.fault(bus, fault),
            Stop::Breach(breach) => self.refuse(bus, breach),
            Stop::Privilege(breach) => {
                bus.log.note(breach);
                self.report(bus, PRIVILEGE);
            }
        }
    }

    /// The command at the place reached, whole and checked.
    fn fetch(&mut self, bus: &mut Bus) -> Result<Packet, Stop> {
        let (batch, bit) = (self.batch(), self.bit);
        let [head, tail, start, size] = [HEAD, TAIL, START, CONTROL].map(|r| self.regs.get(r));
        let size = (size >> 12 & 0x1FF) + 1 << 12;
        let head = head & 0x1F_FFFF;
        let place = |i: usize| match batch {
            Some(level) => (level.space, level.at.wrapping_add(i as u64 * 4)),
            None => (Space::Global, (start + (head + i as u32 * 4) % size) as u64),
        };
        let mut port = self.port(bus);
        let first = port.read(place(0).0, place(0).1)?;
        let length = decode::length(bit, first).unwrap_or(1);
        let mut words = Vec::with_capacity(length);
        words.push(first);
        for i in 1..length {
            words.push(port.read(place(i).0, place(i).1)?);
        }
        let packet = decode::command(bit, place(0).1, &words)?;
        if batch.is_none() && (tail + size - head) % size < length as u32 * 4 {
            return Err(Fields(&packet).breach("2c2:1125", "the tail lies inside a command").into());
        }
        if let Some(running) = &mut self.running {
            running.order.next(&packet)?;
        }
        Ok(packet)
    }

    /// Runs one command and moves on. Gives the packets that are due.
    fn one(&mut self, bus: &mut Bus, packet: Packet) -> Option<Vec<Packet>> {
        let length = packet.words.len() as u32 * 4;
        let (name, first) = (packet.name, packet.words[0]);
        let skip = self.running.as_ref().is_some_and(|r| r.skip) && name != "MI_SET_PREDICATE";
        let inside = self.batch().is_some();
        let quiet = rounds::quiet(&packet);
        let then = if skip { Ok(Then::Next) } else { self.execute(bus, &packet) };
        if !quiet || then.is_err() {
            self.rounds.forget();
        }
        let then = match then {
            Ok(then) => then,
            Err(stop) => {
                let on = matches!(stop, Stop::Privilege(_));
                self.stop(bus, stop);
                if !on {
                    return None;
                }
                Then::Next
            }
        };
        if let Then::Wait(why) = then {
            // Someone else's turn while it waits; it comes back to the same
            // command.
            if self.running.as_ref().is_some_and(|r| r.arbitrate) {
                if self.called() { self.give_way(bus) } else { self.leave(bus, why) }
            }
            return None;
        }
        if matches!(then, Then::Next) {
            self.advance(length);
        }
        let running = self.running.as_mut()?;
        if inside || !running.batches.is_empty() {
            running.seen.push(packet);
        }
        let given = (matches!(then, Then::Ended) || running.seen.full()).then(|| running.seen.take());
        if matches!(then, Then::Ended) {
            return given;
        }
        // Draws and dispatches are left between two of them only, and at
        // once if their registers allow it (9, "Preemption").
        let gives_way = match name {
            "MI_ARB_CHECK" => true,
            "3DPRIMITIVE" => self.regs.get(0x0EC) & 1 != 0,
            "GPGPU_WALKER" => self.regs.get(0x0E4) & 6 != 4,
            "MI_ARB_ON_OFF" => first & 1 != 0,
            _ => false,
        };
        if gives_way {
            self.give_way(bus);
        }
        given
    }

    fn advance(&mut self, bytes: u32) {
        match self.running.as_mut().and_then(|r| r.batches.last_mut()) {
            Some(level) => level.at = level.at.wrapping_add(bytes as u64),
            None => {
                let head = self.regs.get(HEAD);
                let size = (self.regs.get(CONTROL) >> 12 & 0x1FF) + 1 << 12;
                let to = (head & 0x1F_FFFF) + bytes;
                // Bits 31:21 count the times round.
                let head = if to >= size { (head & !0x1F_FFFF).wrapping_add(1 << 21) | (to - size) } else { head & !0x1F_FFFF | to };
                self.regs.set(HEAD, head);
            }
        }
    }

    /// Whether what runs may only use what a program may (8:34).
    fn is_program(&self) -> bool {
        self.batch().is_some_and(|b| b.space != Space::Global) && self.regs.get(GFX_MODE) & 3 == 0
    }

    fn space(&self, global: bool) -> Space {
        if global { Space::Global } else { self.program() }
    }

    /// Memory for a command that says which space it means.
    fn target(&self, f: &Fields, global: &str) -> Result<Space, Stop> {
        let global = f.on(global);
        if global && self.is_program() {
            return Err(Stop::Privilege(f.breach("8:34", "a program's batch uses its own addresses only")));
        }
        Ok(self.space(global))
    }

    fn privileged(&self, f: &Fields) -> Result<(), Stop> {
        if self.is_program() {
            return Err(Stop::Privilege(f.breach("8:34", "this command is not for a program's batch")));
        }
        Ok(())
    }

    // Registers as commands reach them.

    /// The register a command means: an offset from this engine's base, one
    /// of the render engine's that stands for this one's, or as it is.
    fn register(&self, offset: u64, from_base: bool, remap: bool) -> u32 {
        let offset = offset as u32;
        if from_base {
            self.base + offset
        } else if remap && (0x2000..0x2800).contains(&offset) {
            offset - 0x2000 + self.base
        } else {
            offset
        }
    }

    fn get_register(&mut self, bus: &mut Bus, reg: u32) -> u32 {
        match reg.wrapping_sub(self.base) {
            offset @ 0..0x1000 => self.read(offset, bus),
            _ => bus.regs.read(reg),
        }
    }

    fn set_register(&mut self, bus: &mut Bus, f: &Fields, reg: u32, value: u32) -> Result<(), Stop> {
        if self.is_program() && !self.may_write(reg) {
            return Err(Stop::Privilege(Breach { address: reg as u64, value: value as u64, ..f.breach("8:35", "a program's batch may not write this register") }));
        }
        match reg.wrapping_sub(self.base) {
            offset @ 0..0x1000 => self.write(offset, value, bus),
            _ if [0x2000, 0x2_2000, 0x1_A000].iter().any(|b| reg.wrapping_sub(*b) < 0x1000) => {
                return Err(f.breach("8:35", "an engine sets its own registers only").into());
            }
            _ => bus.regs.write(reg, value),
        }
        Ok(())
    }

    /// The registers any batch may write (8:35 to 8:39), and those the
    /// driver named in FORCE_TO_NONPRIV (2c1:961).
    fn may_write(&self, reg: u32) -> bool {
        let offset = reg.wrapping_sub(self.base);
        let own = match self.index {
            0 => matches!(offset,
                0x084 | 0x094 | 0x0C0 | 0x158 | 0x178 | 0x17C | 0x290..=0x294 | 0x2C8 | 0x2D8 | 0x2F0 | 0x2F8 | 0x300..=0x354 | 0x360..=0x367
                | 0x3BC | 0x400..=0x447 | 0x448..=0x478 | 0x4A0..=0x4AF | 0x500..=0x50B | 0x5B0..=0x5BF | 0x5D0..=0x5DF | 0x600..=0x67F
                | 0x690..=0x69F | 0x960..=0x96F | 0xAA0),
            1 => matches!(offset, 0x094 | 0x0C0 | 0x178 | 0x17C | 0x200..=0x27F | 0x3BC | 0x41C | 0x600..=0x67F),
            _ => matches!(offset, 0x084 | 0x094 | 0x0C0 | 0x158 | 0x178 | 0x17C | 0x290..=0x294 | 0x3BC | 0x400..=0x41F | 0x500..=0x50B | 0x600..=0x67F),
        };
        let shared = match self.index {
            0 => matches!(reg,
                0x4200..=0x420B | 0x4400..=0x4417 | 0x5200..=0x521F | 0x5240..=0x525F | 0x5280..=0x528F | 0x7000 | 0x7004 | 0x7008 | 0x7014
                | 0x7038 | 0x7040 | 0xB100 | 0xB118 | 0xB134 | 0xB138 | 0xB158 | 0xB15C | 0xE518),
            1 => matches!(reg, 0x4480..=0x4497),
            _ => matches!(reg, 0x42C0..=0x42CB | 0x4580..=0x4597),
        };
        let named = (0x4D0..0x500).chain([0x010, 0x014, 0x018, 0x01C, 0x1E0, 0x1E4, 0x1E8, 0x1EC]).step_by(4);
        own || shared || named.into_iter().any(|slot| reg != 0 && self.regs.get(slot) & 0x03FF_FFFC == reg)
    }

    fn general(&self, index: u32) -> u64 {
        let low = GENERAL + index * 8;
        self.regs.get(low) as u64 | (self.regs.get(low + 4) as u64) << 32
    }
    fn set_general(&mut self, index: u32, value: u64) {
        let low = GENERAL + index * 8;
        self.regs.set(low, value as u32);
        self.regs.set(low + 4, (value >> 32) as u32);
    }

    // Commands.

    fn execute(&mut self, bus: &mut Bus, packet: &Packet) -> Result<Then, Stop> {
        let f = Fields(packet);
        let words = &packet.words;
        match packet.name {
            "MI_NOOP" if words[0] & 1 << 22 != 0 => self.regs.set(NOOP_ID, words[0] & 0x3F_FFFF),
            "MI_USER_INTERRUPT" => bus.irq.raise(self.index, irq::USER),
            "MI_ARB_ON_OFF" => {
                self.privileged(&f)?;
                if let Some(running) = &mut self.running {
                    running.arbitrate = words[0] & 1 != 0;
                }
            }
            "MI_BATCH_BUFFER_START" => return self.batch_start(&f),
            "MI_BATCH_BUFFER_END" => {
                if f.on("End Context") {
                    return Err(f.breach("2a:965", "End Context stands in a context's image only").into());
                }
                if self.batch().is_none() {
                    return Err(f.breach("2a:965", "there is no batch to end").into());
                }
                return self.batch_end(packet, false);
            }
            "MI_CONDITIONAL_BATCH_BUFFER_END" => {
                let space = self.target(&f, "Use Global GTT")?;
                if self.batch().is_none() {
                    return Err(f.breach("2a:973", "there is no batch to end").into());
                }
                if f.on("Compare Semaphore") {
                    let at = f.get("Compare Address");
                    let mut port = self.port(bus);
                    let first = port.read(space, at)?;
                    let value = if f.on("Compare Mask Mode") { port.read(space, at + 4)? & first } else { first };
                    if !compare(f.get("Compare Operation"), value, words[1]) {
                        return self.batch_end(packet, !f.on("End Current Batch Buffer Level"));
                    }
                }
            }
            "MI_STORE_DATA_IMM" => {
                let space = self.target(&f, "Use Global GTT")?;
                let at = f.get("Address");
                if f.on("Store Qword") {
                    for (i, pair) in words[3..].chunks(2).enumerate() {
                        self.port(bus).write_long(space, at + i as u64 * 8, long(pair))?;
                    }
                } else {
                    for (i, &word) in words[3..].iter().enumerate() {
                        self.port(bus).write(space, at + i as u64 * 4, word)?;
                    }
                }
            }
            "MI_STORE_DATA_INDEX" => {
                self.privileged(&f)?;
                let page = self.status_page(f.on("Use Per-Process Hardware Status Page"));
                for (i, &word) in words[2..].iter().enumerate() {
                    self.port(bus).write(Space::Global, page + f.get("Offset") + i as u64 * 4, word)?;
                }
            }
            "MI_LOAD_REGISTER_IMM" => {
                let bytes = f.get("Byte Write Disables") as u32;
                for pair in words[1..].chunks(2) {
                    let reg = self.register(pair[0] as u64 & 0x7F_FFFC, f.on("Add CS MMIO Start Offset"), f.on("MMIO Remap Enable"));
                    if bytes == 0xF {
                        continue;
                    }
                    if bytes != 0 && (0x8800..=0x88FF).contains(&reg) || reg >= 0xC_0000 && self.is_program() {
                        return Err(f.breach("2a:1002", "this register is not loaded so").into());
                    }
                    let mut value = pair[1];
                    if bytes != 0 {
                        let keep = (0..4).filter(|b| bytes >> b & 1 != 0).fold(0u32, |m, b| m | 0xFF << (b * 8));
                        value = value & !keep | self.get_register(bus, reg) & keep;
                    }
                    match self.set_register(bus, &f, reg, value) {
                        // The rest of the list is still loaded.
                        Err(stop @ Stop::Privilege(_)) => self.stop(bus, stop),
                        other => other?,
                    }
                }
            }
            "MI_LOAD_REGISTER_MEM" => {
                let space = self.target(&f, "Use Global GTT")?;
                let value = self.port(bus).read(space, f.get("Memory Address"))?;
                let reg = self.register(f.get("Register Address"), f.on("Add CS MMIO Start Offset"), f.on("MMIO Remap Enable"));
                self.set_register(bus, &f, reg, value)?;
            }
            "MI_LOAD_REGISTER_REG" => {
                let from = self.register(f.get("Source Register Address"), f.on("Add CS MMIO Start Offset Source"), f.on("MMIO Remap Enable Source"));
                let to = f.get("Destination Register Address");
                let to = self.register(to, f.on("Add CS MMIO Start Offset Destination"), f.on("MMIO Remap Enable Destination"));
                let value = self.get_register(bus, from);
                self.set_register(bus, &f, to, value)?;
            }
            "MI_STORE_REGISTER_MEM" => {
                let space = self.target(&f, "Use Global GTT")?;
                let reg = self.register(f.get("Register Address"), f.on("Add CS MMIO Start Offset"), f.on("MMIO Remap Enable"));
                if !f.on("Predicate Enable") || self.regs.get(PREDICATE_RESULT) & 1 != 0 {
                    let value = self.get_register(bus, reg);
                    self.port(bus).write(space, f.get("Memory Address"), value)?;
                }
            }
            "MI_COPY_MEM_MEM" => {
                let from = self.target(&f, "Use Global GTT Source")?;
                let to = self.target(&f, "Use Global GTT Destination")?;
                let value = self.port(bus).read(from, f.get("Source Memory Address"))?;
                self.port(bus).write(to, f.get("Destination Memory Address"), value)?;
            }
            "MI_UPDATE_GTT" => {
                self.privileged(&f)?;
                let first = (f.get("Entry Address") >> 12) as u32;
                for (i, entry) in words[2..].chunks(2).enumerate() {
                    bus.memory.set_global_entry(first.wrapping_add(i as u32) & 0xF_FFFF, long(entry), &mut bus.log);
                }
            }
            "MI_MATH" => self.math(&words[1..]),
            "MI_PREDICATE" => self.predicate(&f),
            "MI_SET_PREDICATE" => {
                let result = self.regs.get(PREDICATE_RESULT) & 1 != 0;
                let second = self.regs.get(PREDICATE_RESULT_2) & 1 != 0;
                let skip = match f.get("Predicate Enable") {
                    1 => !second,
                    2 => second,
                    3 => !result,
                    4 => result,
                    0xF => true,
                    _ => false,
                };
                if let Some(running) = &mut self.running {
                    running.skip = skip;
                }
            }
            "MI_SEMAPHORE_WAIT" => {
                let value = if f.on("Register Poll Mode") {
                    self.get_register(bus, f.get("Semaphore Address") as u32)
                } else {
                    let space = self.target(&f, "Memory Type")?;
                    self.port(bus).read(space, f.get("Semaphore Address"))?
                };
                if !compare(f.get("Compare Operation"), value, words[1]) {
                    bus.irq.raise(self.index, irq::SEMAPHORE);
                    return Ok(Then::Wait(Away::Semaphore));
                }
            }
            "MI_ATOMIC" => self.atomic(bus, &f)?,
            "MI_FLUSH_DW" => {
                if f.on("TLB Invalidate") {
                    self.cache.flush();
                }
                let at = f.get("Destination Address");
                self.post_sync(bus, &f, f.get("Post-Sync Operation"), at)?;
                if f.on("Notify Enable") {
                    bus.irq.raise(self.index, irq::NOTIFY);
                }
            }
            "PIPE_CONTROL" => {
                if f.on("TLB Invalidate") {
                    self.cache.flush();
                }
                let at = f.get("Address") | f.get("Address High") << 32;
                if f.on("LRI Post Sync Operation") {
                    self.set_register(bus, &f, at as u32 & 0x7F_FFFC, f.get("Immediate Data") as u32)?;
                } else {
                    self.post_sync(bus, &f, f.get("Post Sync Operation"), at)?;
                }
                if f.on("Notify Enable") {
                    bus.irq.raise(self.index, irq::NOTIFY);
                }
            }
            "MI_REPORT_HEAD" => {
                let page = self.status_page(false);
                let head = self.regs.get(HEAD);
                self.port(bus).write(Space::Global, page + 16, head)?;
            }
            "MI_REPORT_PERF_COUNT" => {
                self.target(&f, "Use Global GTT")?;
            }
            "MI_WAIT_FOR_EVENT" | "MI_WAIT_FOR_EVENT_2" | "MI_LOAD_SCAN_LINES_INCL" | "MI_LOAD_SCAN_LINES_EXCL" | "MI_DISPLAY_FLIP" => {
                return Err(f.breach("the model", "this model's engines do not wait for the display").into());
            }
            _ => {}
        }
        Ok(Then::Next)
    }

    fn status_page(&self, own: bool) -> u64 {
        match &self.running {
            Some(r) if own => r.descriptor & 0xFFFF_F000,
            _ => self.regs.get(STATUS_PAGE) as u64,
        }
    }

    /// The write at the end of a flush; what a program may not is dropped,
    /// the flush is not (8:35).
    fn post_sync(&mut self, bus: &mut Bus, f: &Fields, operation: u64, at: u64) -> Result<(), Stop> {
        let value = match operation {
            0 => return Ok(()),
            1 => f.get("Immediate Data"),
            // No pixel is drawn here.
            2 => 0,
            _ => crate::ticks(bus.memory.now()) & 0xF_FFFF_FFFF,
        };
        let global = f.on("Destination Address Type");
        if self.is_program() && (global || f.on("Store Data Index")) {
            return Err(Stop::Privilege(f.breach("8:35", "a program's flush writes to its own addresses only")));
        }
        let (space, at) = if f.on("Store Data Index") {
            (Space::Global, self.status_page(!global) + (at & 0xFF8))
        } else {
            (self.space(global), at)
        };
        Ok(self.port(bus).write_long(space, at, value)?)
    }

    fn batch_start(&mut self, f: &Fields) -> Result<Then, Stop> {
        if f.on("Predication Enable") && self.regs.get(PREDICATE_RESULT_1) & 1 == 0 {
            return Ok(Then::Next);
        }
        let length = f.0.words.len() as u32 * 4;
        let now = self.batch();
        // What a program's batch starts is a program's too (2a:966).
        let program = f.on("Address Space Indicator") || now.is_some_and(|b| b.space != Space::Global);
        let next = Level { at: f.get("Batch Buffer Start Address"), space: self.space(!program) };
        let second = f.on("Second Level Batch Buffer") && now.is_some();
        let nested = self.regs.get(MODE) & 1 << 12 != 0;
        let depth = self.running.as_ref().map_or(0, |r| r.batches.len());
        if second && depth >= if nested { 3 } else { 2 } {
            return Err(f.breach("2a:966", "batches are nested deeper than the mode allows").into());
        }
        if second || now.is_none() {
            self.advance(length);
        }
        let Some(running) = &mut self.running else { return Ok(Then::Next) };
        if !second {
            running.batches.pop();
        }
        running.batches.push(next);
        Ok(Then::Moved)
    }

    fn batch_end(&mut self, packet: &Packet, all: bool) -> Result<Then, Stop> {
        let Some(running) = &mut self.running else { return Ok(Then::Next) };
        running.batches.pop();
        if all {
            running.batches.clear();
        }
        if !running.batches.is_empty() {
            return Ok(Then::Moved);
        }
        running.order.end(packet)?;
        Ok(Then::Ended)
    }

    /// The unit with its two sources, its result and two flags (2a:1021).
    fn math(&mut self, program: &[u32]) {
        let (mut a, mut b, mut result, mut zero, mut carry) = (0u64, 0u64, 0u64, false, false);
        for op in program {
            let (opcode, x, y) = (op >> 20, op >> 10 & 0x3FF, op & 0x3FF);
            match opcode {
                0x080 | 0x480 | 0x081 | 0x481 => {
                    let value = match opcode & 0xFF {
                        0x81 => 0,
                        _ if y == 0x31 => result,
                        _ => self.general(y & 0xF),
                    };
                    let value = if opcode & 0x400 != 0 { !value } else { value };
                    *(if x == 0x20 { &mut a } else { &mut b }) = value;
                }
                0x100..=0x104 => {
                    (result, carry) = match opcode {
                        0x100 => a.overflowing_add(b),
                        0x101 => a.overflowing_sub(b),
                        0x102 => (a & b, false),
                        0x103 => (a | b, false),
                        _ => (a ^ b, false),
                    };
                    zero = result == 0;
                }
                0x180 | 0x580 => {
                    let flag = |f: bool| if f { !0 } else { 0 };
                    let value = match y {
                        0x31 => result,
                        0x32 => flag(zero),
                        _ => flag(carry),
                    };
                    self.set_general(x & 0xF, if opcode & 0x400 != 0 { !value } else { value });
                }
                _ => {}
            }
        }
    }

    /// MI_PREDICATE (2a:1029), from its sources at 400h and 408h.
    fn predicate(&mut self, f: &Fields) {
        let long = |r: u32| self.regs.get(r) as u64 | (self.regs.get(r + 4) as u64) << 32;
        let delta = long(0x400).wrapping_sub(long(0x408));
        let compared = match f.get("Compare Operation") {
            0 => true,
            1 => false,
            2 => delta == 0,
            _ => delta == long(0x410),
        };
        if f.get("Compare Operation") == 2 {
            self.regs.set(0x410, delta as u32);
            self.regs.set(0x414, (delta >> 32) as u32);
        }
        let state = self.regs.get(PREDICATE_RESULT) & 1 != 0;
        let combined = match f.get("Combine Operation") {
            0 => compared,
            1 => compared & state,
            2 => compared | state,
            _ => compared ^ state,
        };
        match f.get("Load Operation") {
            2 => self.regs.set(PREDICATE_RESULT, combined as u32),
            3 => self.regs.set(PREDICATE_RESULT, !combined as u32),
            _ => {}
        }
    }

    /// Whole numbers of 32 and 64 bits; the floats are the shaders'.
    fn atomic(&mut self, bus: &mut Bus, f: &Fields) -> Result<(), Stop> {
        let space = self.target(f, "Memory Type")?;
        let at = f.get("Memory Address") | f.get("Memory Address High") << 32;
        let opcode = f.get("ATOMIC OPCODE");
        let wide = opcode >> 4 == 2;
        if opcode > 0x2E {
            return Err(f.breach("the model", "this model's atomic operations are of whole numbers").into());
        }
        let mask = if wide { u64::MAX } else { u32::MAX as u64 };
        let (one, two) = if f.on("Inline Data") {
            let w = &f.0.words;
            (w[3] as u64 | (w[5] as u64) << 32, w[4] as u64 | (w[6] as u64) << 32)
        } else {
            (self.general(0), self.general(2))
        };
        let (one, two) = (one & mask, two & mask);
        let mut port = self.port(bus);
        let old = if wide { port.read_long(space, at)? } else { port.read(space, at)? as u64 };
        let signed = |v: u64| if wide { v as i64 } else { v as u32 as i32 as i64 };
        let new = match opcode & 0xF {
            1 => old & one,
            2 => old | one,
            3 => old ^ one,
            4 => one,
            5 => old.wrapping_add(1),
            6 => old.wrapping_sub(1),
            7 => old.wrapping_add(one),
            8 => old.wrapping_sub(one),
            9 => one.wrapping_sub(old),
            0xA => if signed(old) >= signed(one) { old } else { one },
            0xB => if signed(old) <= signed(one) { old } else { one },
            0xC => old.max(one),
            0xD => old.min(one),
            _ => if old == one { two } else { old },
        } & mask;
        if wide { port.write_long(space, at, new)? } else { port.write(space, at, new as u32)? }
        if f.on("Return Data Control") {
            self.set_general(4, old);
        }
        Ok(())
    }
}

fn long(pair: &[u32]) -> u64 {
    pair[0] as u64 | (pair.get(1).copied().unwrap_or(0) as u64) << 32
}
