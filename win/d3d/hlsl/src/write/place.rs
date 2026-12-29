//! Gives every temporary a component of a register, as long as it is needed.

use super::pack::Bundles;
use super::select::{Body, Got};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::Opcode;

/// Registers of a shader, arrays included.
const REGISTERS: usize = 4096;

/// Register and component of each temporary, and how many registers there are.
pub struct Places {
    pub of: Vec<(u32, u8)>,
    pub count: u32,
}

/// The blocks around each instruction: which one, and its parents.
struct Blocks {
    /// Parent, depth, first and last instruction, whether it is a loop's.
    all: Vec<(usize, u32, usize, usize, bool)>,
    of: Vec<usize>,
}

impl Blocks {
    fn of(b: &Body) -> Blocks {
        let mut s = Blocks { all: vec![(0, 0, 0, b.code.len(), false)], of: Vec::with_capacity(b.code.len()) };
        let mut now = 0;
        for (at, i) in b.code.iter().enumerate() {
            if matches!(i.op, Opcode::Else | Opcode::EndIf | Opcode::EndLoop) {
                s.all[now].3 = at;
                now = s.all[now].0;
            }
            s.of.push(now);
            if matches!(i.op, Opcode::If | Opcode::Else | Opcode::Loop) {
                s.all.push((now, s.all[now].1 + 1, at, b.code.len(), i.op == Opcode::Loop));
                now = s.all.len() - 1;
            }
        }
        s
    }

    fn common(&self, mut a: usize, mut b: usize) -> usize {
        while a != b {
            if self.all[a].1 >= self.all[b].1 {
                a = self.all[a].0;
            } else {
                b = self.all[b].0;
            }
        }
        a
    }
}

/// From when to when each temporary holds something: twice the instruction's
/// number, and one more where it is written.
fn spans(b: &Body) -> Vec<Option<(usize, usize)>> {
    let blocks = Blocks::of(b);
    let n = b.temps as usize;
    let mut common: Vec<Option<usize>> = vec![None; n];
    for (at, i) in b.code.iter().enumerate() {
        let mut see = |t: u32| {
            let own = blocks.of[at];
            let c = &mut common[t as usize];
            *c = Some(c.map_or(own, |c| blocks.common(c, own)));
        };
        i.reads(&mut see);
        i.writes(&mut see);
    }
    let mut all: Vec<Option<(usize, usize)>> = vec![None; n];
    for (at, i) in b.code.iter().enumerate() {
        let mut see = |t: u32, write: usize| {
            let (mut first, mut last) = (2 * at + write, 2 * at + write);
            // A loop within that may come here again.
            let (mut block, end) = (blocks.of[at], common[t as usize]);
            while Some(block) != end && block != 0 {
                let (parent, _, from, to, is_loop) = blocks.all[block];
                if is_loop {
                    (first, last) = (2 * from, 2 * to + 1);
                }
                block = parent;
            }
            let s = all[t as usize].get_or_insert((first, last));
            *s = (s.0.min(first), s.1.max(last));
        };
        i.reads(&mut |t| see(t, 0));
        i.writes(&mut |t| see(t, 1));
    }
    all
}

/// What lies in a component, by its beginning.
#[derive(Default)]
struct Lane(BTreeMap<usize, usize>);

impl Lane {
    fn is_free(&self, (first, last): (usize, usize)) -> bool {
        self.0.range(..=last).next_back().is_none_or(|(_, &end)| end < first)
    }
}

/// Finds each of `left` a component of `lanes`.
fn fit(lanes: &[Lane; 4], left: &[(u32, Option<u8>, (usize, usize))], taken: &mut [u8; 4], n: usize) -> bool {
    let Some(&(_, half, span)) = left.get(n) else { return true };
    (0..4u8).any(|c| {
        // The low half of a double lies in x or z, the high one behind it.
        let fits = match half {
            None => true,
            Some(0) => c % 2 == 0,
            Some(_) => n > 0 && c == taken[n - 1] + 1,
        };
        if !fits || taken[..n].contains(&c) || !lanes[usize::from(c)].is_free(span) {
            return false;
        }
        taken[n] = c;
        fit(lanes, left, taken, n + 1)
    })
}

pub fn place(b: &Body, bundles: &Bundles) -> Got<Places> {
    let spans = spans(b);
    let mut half: Vec<Option<(u32, u8)>> = vec![None; b.temps as usize];
    for &[low, high] in &b.pairs {
        half[low as usize] = Some((high, 0));
        half[high as usize] = Some((low, 1));
    }
    let mut order: Vec<(usize, u32)> = (0..b.temps).filter(|&t| bundles.root(t) == t).filter_map(|t| Some((bundles.members[t as usize].iter().filter_map(|&m| Some(spans[m as usize]?.0)).min()?, t))).collect();
    order.sort_unstable();
    let mut registers: Vec<[Lane; 4]> = Vec::new();
    let mut of = vec![(0, 0); b.temps as usize];
    for (_, root) in order {
        let there = bundles.members[root as usize].iter().copied().filter(|&m| spans[m as usize].is_some());
        let mut members: Vec<(u32, Option<u8>, (usize, usize))> = Vec::with_capacity(4);
        let mut last = Vec::with_capacity(4);
        for m in there {
            let span = spans[m as usize].unwrap_or_default();
            match half[m as usize] {
                Some((other, 0)) if spans[other as usize].is_some() => members.extend([(m, Some(0), span), (other, Some(1), spans[other as usize].unwrap_or_default())]),
                Some((other, 1)) if spans[other as usize].is_some() => {}
                _ => last.push((m, None, span)),
            }
        }
        members.append(&mut last);
        members.truncate(4);
        let mut taken = [0; 4];
        let mut r = 0;
        loop {
            if r == registers.len() {
                if r == REGISTERS {
                    return Err("the shader needs more than 4096 registers");
                }
                registers.push(Default::default());
            }
            if fit(&registers[r], &members, &mut taken, 0) {
                break;
            }
            r += 1;
        }
        for (&(m, _, span), c) in members.iter().zip(taken) {
            registers[r][usize::from(c)].0.insert(span.0, span.1);
            of[m as usize] = (r as u32, c);
        }
    }
    Ok(Places { of, count: registers.len() as u32 })
}
