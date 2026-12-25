//! Statements and calls. The form has blocks, `Break` and nothing to jump out
//! of a function that stands inline: who jumps sets a flag, and what follows
//! where the ways meet again asks for it. Lanes that need their neighbours'
//! numbers (slopes) stay together: there a mask says who counts.

use super::place::{Place, Root, Vals};
use super::{Frame, Home, Lower, Target};
use crate::pre::lex::reach;
use crate::report::{Got, Span, Stop};
use crate::tree::{Case, Do, E, F, Hint, Inside, Role, S, V, What};
use crate::types::Ty;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::vec::Vec;
use opos_shader::{Bin, Cmp, Op, Place as Memory, Stage, Value, Var};

/// A loop is unrolled at most so often.
const MOST: u32 = 1024;
/// Without being asked, so often, and into so many instructions.
const FEW: u32 = 32;
const SMALL: usize = 1024;
/// More `else if` than these do not nest.
const CHAIN: usize = 8;

/// What holds of the statements that follow a jump: a block for those who did
/// not jump, or a mask.
#[derive(Clone, Default)]
struct Guard {
    /// None: nobody jumped yet.
    how: Option<How>,
    /// Targets that were jumped to.
    flags: Vec<usize>,
    /// Constants at the end of the last block.
    known: Vec<(Var, u64)>,
}

#[derive(Clone)]
enum How {
    /// The mask from before.
    Mask(Option<Value>),
    /// What the open block asked for.
    Block(Value),
}

/// The parts of a loop.
#[derive(Clone, Copy)]
struct Parts<'t> {
    at: Span,
    on: Option<E>,
    step: Option<E>,
    body: S,
    late: bool,
    inside: &'t Inside,
}

/// How a loop is unrolled.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// As long as it is known whether it goes on.
    Known,
    /// Until it is known that it does not.
    Whole,
    /// No more often than allowed.
    Cut,
}

/// How a try to unroll ended.
enum Unrolled {
    /// So often it came to the end of the body.
    Yes(u32),
    /// It goes on for longer than allowed, or nobody knows for how long.
    No,
}

impl Lower<'_> {
    // ---- Jumps ----

    fn open_target(&mut self, breaks: bool) -> usize {
        let no = self.c.bool(false);
        let flag = self.c.fresh(no, self.loops > 0);
        self.targets.push(Target { flag, outer: self.loops, breaks });
        self.targets.len() - 1
    }

    /// Everybody who jumped here has arrived.
    fn close_target(&mut self, t: usize) {
        self.targets.truncate(t);
        self.jumped.retain(|&x| x < t);
    }

    fn jump(&mut self, t: usize) {
        let Target { flag, outer, breaks } = self.targets[t];
        self.furthest = self.furthest.min(t);
        if breaks && self.loops == outer + 1 {
            return self.c.act(Op::Break);
        }
        let yes = self.c.bool(true);
        self.c.set(flag, yes);
        if self.loops > outer {
            if let Some(list) = self.crossed.last_mut() {
                list.push(t);
            }
            self.c.act(Op::Break);
        } else if !self.jumped.contains(&t) {
            self.jumped.push(t);
        }
    }

    /// Some jumped (to `new`), and more follows: opens what keeps them out.
    /// `slopes`: what follows asks for them. True: nobody is left.
    fn after(&mut self, g: &mut Guard, new: &[usize], slopes: bool) -> bool {
        // Those whose way leads out of this loop of the form leave it.
        for &t in new {
            if self.loops > self.targets[t].outer {
                let on = self.c.get(self.targets[t].flag);
                if self.c.known(on) == Some(0) {
                    continue;
                }
                self.c.enter();
                self.c.act(Op::Break);
                let closed = self.c.leave();
                let on = match self.c.mask {
                    Some(m) => self.c.bin(Bin::And, m, on),
                    None => on,
                };
                self.c.finish_if(on, closed, None);
                self.jumped.retain(|&x| x != t);
                if let Some(list) = self.crossed.last_mut() {
                    list.push(t);
                }
                if self.c.known(on) == Some(1) {
                    return true;
                }
            } else if !g.flags.contains(&t) {
                g.flags.push(t);
            }
        }
        if !new.iter().any(|t| g.flags.contains(t)) {
            return false;
        }
        let survivors = core::mem::take(&mut self.survivors);
        let flat = match &g.how {
            Some(How::Mask(_)) => true,
            Some(How::Block(_)) => false,
            None => self.c.mask.is_some() || slopes && self.stage == Stage::Pixel,
        };
        if !flat {
            // Inside of the block that is still open they know more.
            self.shut(g);
        }
        g.known.extend(survivors);
        let mut gone = self.c.bool(false);
        for &t in &g.flags {
            let flag = self.c.get(self.targets[t].flag);
            gone = self.c.bin(Bin::Or, gone, flag);
        }
        let stay = self.c.not(gone);
        match self.c.known(stay) {
            Some(0) => return true,
            Some(_) => return false,
            None => {}
        }
        if flat {
            let before = match g.how {
                Some(How::Mask(m)) => m,
                _ => self.c.mask,
            };
            g.how = Some(How::Mask(before));
            self.c.mask = Some(before.map_or(stay, |m| self.c.bin(Bin::And, m, stay)));
        } else {
            self.c.enter();
            self.c.assume(&g.known);
            g.how = Some(How::Block(stay));
        }
        false
    }

    /// Closes the block of a guard, if one is open.
    fn shut(&mut self, g: &mut Guard) {
        if let Some(How::Block(on)) = g.how {
            let closed = self.c.leave();
            g.known = closed.1.known();
            self.c.finish_if(on, closed, None);
            g.how = None;
        }
    }

    fn end(&mut self, mut g: Guard) {
        if let Some(How::Mask(before)) = g.how {
            self.c.mask = before;
        }
        self.shut(&mut g);
    }

    // ---- Statements ----

    fn list(&mut self, all: &[S]) -> Got<bool> {
        let mut g = Guard::default();
        let mut gone = false;
        for (k, &s) in all.iter().enumerate() {
            let before = core::mem::take(&mut self.jumped);
            gone = self.stmt(s)?;
            let new = core::mem::replace(&mut self.jumped, before);
            for &t in &new {
                if !self.jumped.contains(&t) {
                    self.jumped.push(t);
                }
            }
            if gone || self.c.ended() {
                gone = true;
                break;
            }
            if !new.is_empty() {
                let slopes = all[k + 1..].iter().any(|&s| self.p.stmt(s).slopes);
                if self.after(&mut g, &new, slopes) {
                    gone = true;
                    break;
                }
            }
        }
        self.end(g);
        Ok(gone)
    }

    /// Says whether nobody goes on behind it.
    fn stmt(&mut self, s: S) -> Got<bool> {
        let p = self.p;
        let x = p.stmt(s);
        self.deeper(x.at)?;
        let compound = matches!(x.kind, Do::If { .. } | Do::Loop { .. } | Do::Switch { .. });
        let loops = matches!(x.kind, Do::Loop { .. });
        let gone = match self.c.mask {
            Some(mask) if compound && (loops || !x.slopes || self.stage != Stage::Pixel) => {
                // Its own block for those who count; what is inside needs no mask then.
                self.c.mask = None;
                self.c.enter();
                let gone = self.kind(s);
                let closed = self.c.leave();
                self.c.finish_if(mask, closed, None);
                self.c.mask = Some(mask);
                gone?
            }
            _ => self.kind(s)?,
        };
        self.depth -= 1;
        Ok(gone)
    }

    fn kind(&mut self, s: S) -> Got<bool> {
        let p = self.p;
        let x = p.stmt(s);
        match &x.kind {
            Do::Nothing => {}
            &Do::Expr(e) => {
                self.value(e)?;
            }
            &Do::Declare(v, first) => {
                if p.var(v).role != Role::Static {
                    self.reading = first.map_or(x.at, |e| reach(x.at, p.expr(e).at));
                    let value = first.map(|e| self.value(e)).transpose()?;
                    self.new_home(v, value)?;
                }
            }
            Do::Block(all) => return self.list(all),
            Do::If { on, then, other, hint, inside } => return self.choice(x.at, *on, *then, *other, *hint, inside),
            Do::Loop { first, on, step, body, late, hint, inside } => {
                self.list(first)?;
                return self.repeat(Parts { at: x.at, on: *on, step: *step, body: *body, late: *late, inside }, *hint);
            }
            Do::Switch { on, cases, hint, inside } => {
                let before = self.c.effects;
                self.reading = x.at;
                let gone = self.switch(*on, cases, inside)?;
                self.flat(x.at, *hint, before)?;
                return Ok(gone);
            }
            Do::Break => {
                if let Some(&t) = self.breaks.last() {
                    self.jump(t);
                }
                return Ok(true);
            }
            Do::Continue => {
                if let Some(&t) = self.nexts.last() {
                    self.jump(t);
                }
                return Ok(true);
            }
            &Do::Return(value) => {
                self.reading = x.at;
                let v = value.map(|e| self.value(e)).transpose()?;
                if let Some((result, target)) = self.frames.last().map(|f| (f.result, f.target)) {
                    for (k, v) in v.unwrap_or_default().into_iter().enumerate() {
                        self.c.set(Var(result + k as u32), v);
                    }
                    self.jump(target);
                }
                return Ok(true);
            }
            Do::Discard => {
                let on = match self.c.mask {
                    Some(m) => m,
                    None => self.c.bool(true),
                };
                if self.stage != Stage::Pixel {
                    let profile = self.profile;
                    return Err(self.report.error(x.at, 4532, format_args!("cannot map expression to {profile} instruction set")));
                }
                self.c.act(Op::Discard(on));
            }
        }
        Ok(false)
    }

    /// One way of a fork, in the block that is open; its lanes jump by themselves.
    fn way(&mut self, s: Option<S>) -> Got<bool> {
        s.map_or(Ok(false), |s| self.stmt(s))
    }

    /// `[flatten]` runs both ways for everybody: nothing in them may be seen by others.
    fn flat(&mut self, at: Span, hint: Hint, before: usize) -> Got<()> {
        if hint == Hint::Flatten && self.c.effects != before {
            return Err(self.report.error(at, 3705, format_args!("can't flatten if statements that contain side effects")));
        }
        Ok(())
    }

    fn choice(&mut self, at: Span, on: E, then: S, other: Option<S>, hint: Hint, inside: &Inside) -> Got<bool> {
        let flat = self.stage == Stage::Pixel && inside.slopes || hint == Hint::Flatten && self.c.mask.is_some();
        if !flat && self.chain(on, then, other)? {
            return Ok(false);
        }
        self.reading = at;
        let on = self.single(on)?;
        if let Some(k) = self.c.known(on) {
            if self.c.everybody() {
                let asks = self.c.unset.of(on);
                self.c.unset.used(asks, None);
            }
            return self.way(if k != 0 { Some(then) } else { other });
        }
        let before = self.c.effects;
        if flat {
            let mask = self.c.mask;
            self.c.mask = Some(mask.map_or(on, |m| self.c.bin(Bin::And, m, on)));
            let a = self.way(Some(then))?;
            let not = self.c.not(on);
            self.c.mask = Some(mask.map_or(not, |m| self.c.bin(Bin::And, m, not)));
            let b = self.way(other)?;
            self.c.mask = mask;
            self.flat(at, hint, before)?;
            return Ok(a && b && other.is_some());
        }
        self.c.enter();
        let a = self.way(Some(then))?;
        let x = self.c.leave();
        self.c.enter();
        let b = self.way(other)?;
        let y = self.c.leave();
        self.flat(at, hint, before)?;
        // What the others know who go on, if all of one side jumped.
        self.survivors.clear();
        if a != b {
            let (left, stays) = if a { (&x.1, &y.1) } else { (&y.1, &x.1) };
            let before: Vec<(Var, u64)> = left.variables().filter_map(|v| self.c.constant_in(v).map(|k| (v, k))).collect();
            let still = stays.known();
            let changed: BTreeSet<u32> = stays.variables().map(|v| v.0).collect();
            self.survivors.extend(before.into_iter().filter(|(v, _)| !changed.contains(&v.0)));
            self.survivors.extend(still);
        }
        let y = other.is_some().then_some(y);
        self.c.finish_if(on, x, y);
        Ok(a && b && other.is_some())
    }

    /// A long `else if` chain, one after the other instead of one in the other.
    fn chain(&mut self, on: E, then: S, other: Option<S>) -> Got<bool> {
        let p = self.p;
        let (mut links, mut last) = (alloc::vec![(on, then)], other);
        while let Some(s) = last {
            let Do::If { on, then, other, .. } = p.stmt(s).kind else { break };
            links.push((on, then));
            last = other;
        }
        if links.len() <= CHAIN {
            return Ok(false);
        }
        let no = self.c.bool(false);
        let done = self.c.fresh(no, self.loops > 0);
        for (k, (on, s)) in links.into_iter().map(|l| (Some(l.0), l.1)).chain(last.map(|s| (None, s))).enumerate() {
            let left = self.c.get(done);
            let left = self.c.not(left);
            if self.c.known(left) == Some(0) {
                break;
            }
            if k > 0 {
                self.c.enter();
            }
            match on {
                Some(on) => {
                    let on = self.single(on)?;
                    self.c.enter();
                    let yes = self.c.bool(true);
                    self.c.set(done, yes);
                    self.stmt(s)?;
                    let closed = self.c.leave();
                    self.c.finish_if(on, closed, None);
                }
                None => {
                    self.stmt(s)?;
                }
            }
            if k > 0 {
                let closed = self.c.leave();
                self.c.finish_if(left, closed, None);
            }
        }
        Ok(true)
    }

    fn switch(&mut self, on: E, cases: &[Case], inside: &Inside) -> Got<bool> {
        let on = self.single(on)?;
        if cases.iter().filter(|c| !c.body.is_empty()).count() == 1 && cases.iter().any(|c| c.labels.contains(&None)) {
            return Ok(false); // fxc forgets a switch that always does the same
        }
        let t = self.open_target(false);
        self.breaks.push(t);
        let flat = self.stage == Stage::Pixel && inside.slopes;
        // Who goes where; default: who goes nowhere else.
        let mut ways = Vec::with_capacity(cases.len());
        let mut any = self.c.bool(false);
        for case in cases {
            let mut here = self.c.bool(false);
            for label in case.labels.iter().flatten() {
                let label = self.c.u32(*label);
                let same = self.c.cmp(Cmp::Eq, on, label);
                here = self.c.bin(Bin::Or, here, same);
            }
            any = self.c.bin(Bin::Or, any, here);
            ways.push(here);
        }
        let rest = self.c.not(any);
        let (mut gone, mut whole) = (true, false);
        for (case, mut here) in cases.iter().zip(ways) {
            if case.labels.contains(&None) {
                here = self.c.bin(Bin::Or, here, rest);
                whole = true;
            }
            if self.c.known(here) == Some(0) {
                continue;
            }
            let mut body = &case.body[..];
            let falls = matches!(body.last(), Some(&s) if self.p.stmt(s).kind == Do::Break);
            if falls {
                body = &body[..body.len() - 1];
            }
            let left = if self.c.known(here).is_some() {
                self.list(body)?
            } else if flat {
                let mask = self.c.mask;
                self.c.mask = Some(mask.map_or(here, |m| self.c.bin(Bin::And, m, here)));
                let left = self.list(body)?;
                self.c.mask = mask;
                left
            } else {
                self.c.enter();
                let left = self.list(body)?;
                let closed = self.c.leave();
                self.c.finish_if(here, closed, None);
                left
            };
            gone &= left && !falls && !self.jumped.contains(&t);
            if self.c.ended() {
                break;
            }
        }
        self.breaks.pop();
        self.close_target(t);
        self.survivors.clear();
        Ok(gone && whole)
    }

    // ---- Loops ----

    fn repeat(&mut self, parts: Parts, hint: Hint) -> Got<bool> {
        if self.trying {
            // A loop in a loop is tried only for itself.
            self.trying = false;
            return Err(Stop);
        }
        if parts.inside.writes.is_empty() && !parts.inside.busy {
            self.says(parts.at, hint, "doesn't seem to do anything")?;
        }
        let asked = matches!(hint, Hint::Unroll(_)) || parts.inside.literal;
        let slopes = self.stage == Stage::Pixel && parts.inside.slopes;
        if asked || slopes {
            let (most, way) = match hint {
                Hint::Unroll(n @ 1..) => (n.min(MOST), Way::Cut),
                _ if asked => (MOST, Way::Whole),
                _ => (MOST, Way::Known),
            };
            let mark = self.saved();
            match self.unroll(parts, most, way, usize::MAX)? {
                Unrolled::Yes(_) => return Ok(false),
                Unrolled::No if asked => return Err(self.no_unroll(parts.at, most)),
                Unrolled::No => self.restore(mark),
            }
        } else if hint != Hint::Loop {
            let mark = self.saved();
            self.trying = true;
            let went = self.unroll(parts, FEW, Way::Known, SMALL);
            let inner = !core::mem::replace(&mut self.trying, false);
            match went {
                Ok(Unrolled::Yes(n)) => {
                    if n < 2 && hint != Hint::FastOpt {
                        self.says(parts.at, hint, &format!("only executes for {n} iteration(s)"))?;
                    }
                    return Ok(false);
                }
                Err(stop) if self.report.failed() || !(inner || self.wants_literal) => return Err(stop),
                _ => {
                    self.wants_literal = false;
                    self.restore(mark);
                }
            }
        }
        let mark = self.saved();
        match self.turn(parts) {
            Err(_) if self.wants_literal && !self.report.failed() => {
                self.wants_literal = false;
                if hint == Hint::Loop {
                    return Err(self.report.error(parts.at, 3531, format_args!("can't unroll loops marked with loop attribute")));
                }
                self.restore(mark);
                match self.unroll(parts, MOST, Way::Whole, usize::MAX) {
                    Ok(Unrolled::Yes(_)) => Ok(false),
                    // Perhaps the loop around has to be unrolled first.
                    Ok(Unrolled::No) if self.loops > 0 => {
                        self.wants_literal = true;
                        Err(Stop)
                    }
                    Ok(Unrolled::No) => Err(self.no_unroll(parts.at, MOST)),
                    Err(_) if self.loops == 0 || self.report.failed() => Err(self.report.error(parts.at, 3511, format_args!("forced to unroll loop, but unrolling failed."))),
                    Err(stop) => Err(stop),
                }
            }
            went => went,
        }
    }

    /// A loop that is none.
    fn says(&mut self, at: Span, hint: Hint, what: &str) -> Got<()> {
        let done = if hint == Hint::Loop { "consider removing [loop]" } else { "forcing loop to unroll" };
        self.report.warning(at, 3557, format_args!("loop {what}, {done}"))
    }

    fn no_unroll(&mut self, at: Span, most: u32) -> Stop {
        self.report.error(at, 3511, format_args!("unable to unroll loop, loop does not appear to terminate in a timely manner ({most} iterations), use the [unroll(n)] attribute to force an exact higher number"))
    }

    /// Writes the body as often as it runs, at most so often and into so many instructions.
    fn unroll(&mut self, l: Parts, most: u32, way: Way, size: usize) -> Got<Unrolled> {
        self.unrolled.push(true);
        let went = self.rounds(l, most, way, size);
        self.unrolled.pop();
        went
    }

    fn rounds(&mut self, l: Parts, most: u32, way: Way, size: usize) -> Got<Unrolled> {
        let first = self.c.work;
        let t = self.open_target(false);
        self.breaks.push(t);
        let slopes = l.inside.slopes;
        let mut g = Guard::default();
        let (mut n, mut whole) = (0, 0);
        let went = loop {
            if n > 0 || !l.late {
                if let Some(on) = l.on {
                    let on = self.single(on)?;
                    match self.c.known(on) {
                        Some(0) => break Unrolled::Yes(whole),
                        Some(_) => {}
                        None if way == Way::Known => break Unrolled::No,
                        None => {
                            // Who is done leaves.
                            let not = self.c.not(on);
                            if n >= most {
                                break if way == Way::Cut { Unrolled::Yes(whole) } else { Unrolled::No };
                            }
                            if let Some(literal) = self.unrolled.last_mut() {
                                *literal = false;
                            }
                            if self.leaves(&mut g, not, t, slopes) {
                                break Unrolled::Yes(whole);
                            }
                        }
                    }
                }
            }
            if n >= most {
                break if way == Way::Cut { Unrolled::Yes(whole) } else { Unrolled::No };
            }
            if self.c.work - first > size {
                break Unrolled::No;
            }
            n += 1;
            let before = (self.saved(), g.clone());
            match self.body(l.body, &mut g, slopes) {
                Ok(false) => {}
                Ok(true) => break Unrolled::Yes(whole),
                Err(stop) if core::mem::take(&mut self.beyond) && self.report.failed() => {
                    // fxc has a second look at one that it unrolls by itself.
                    if way == Way::Known && self.unrolled.len() == 1 && (l.late || l.step.is_some()) {
                        let at = l.on.map_or(self.p.stmt(l.body).at, |e| self.p.expr(e).at);
                        self.report.error(at, 3696, format_args!("infinite loop detected - loop never exits"));
                    }
                    return Err(stop);
                }
                Err(_) if core::mem::take(&mut self.beyond) => {
                    // An array ends here: nobody comes so far.
                    g = before.1;
                    self.restore(before.0);
                    break Unrolled::Yes(whole);
                }
                Err(stop) => return Err(stop),
            }
            whole += 1;
            if let Some(step) = l.step {
                self.value(step)?;
            }
        };
        self.end(g);
        self.breaks.pop();
        self.close_target(t);
        self.survivors.clear();
        Ok(went)
    }

    /// Lanes where `on` holds jump to `t`; what follows is without them.
    /// True: nobody is left.
    fn leaves(&mut self, g: &mut Guard, on: Value, t: usize, slopes: bool) -> bool {
        let before = core::mem::take(&mut self.jumped);
        if self.c.mask.is_some() || slopes && self.stage == Stage::Pixel {
            let mask = self.c.mask;
            self.c.mask = Some(mask.map_or(on, |m| self.c.bin(Bin::And, m, on)));
            self.jump(t);
            self.c.mask = mask;
        } else {
            self.c.enter();
            self.jump(t);
            let closed = self.c.leave();
            self.survivors.clear();
            self.c.finish_if(on, closed, None);
        }
        let new = core::mem::replace(&mut self.jumped, before);
        for &x in &new {
            if !self.jumped.contains(&x) {
                self.jumped.push(x);
            }
        }
        self.after(g, &new, slopes)
    }

    /// The body once, which `continue` leaves. True: nobody comes to its end.
    fn body(&mut self, body: S, g: &mut Guard, slopes: bool) -> Got<bool> {
        let next = self.open_target(false);
        self.nexts.push(next);
        let before = core::mem::take(&mut self.jumped);
        let gone = self.stmt(body)?;
        let mut new = core::mem::replace(&mut self.jumped, before);
        let more = new.contains(&next);
        new.retain(|&t| t != next);
        for &t in &new {
            if !self.jumped.contains(&t) {
                self.jumped.push(t);
            }
        }
        self.nexts.pop();
        let ended = self.c.ended();
        let none = !ended && !new.is_empty() && self.after(g, &new, slopes);
        self.close_target(next);
        Ok(ended || none || gone && !more)
    }

    /// A loop of the form.
    fn turn(&mut self, l: Parts) -> Got<bool> {
        // What the body changes is not known where it begins again.
        let mut changes: BTreeSet<u32> = BTreeSet::new();
        for v in &l.inside.writes {
            if let Some(Home::Vars(first)) = self.homes.get(v) {
                changes.extend(*first..first + self.p.types.leaves(self.p.var(*v).ty));
            }
        }
        loop {
            let mark = self.saved();
            let there = self.c.shader.vars.len() as u32;
            self.c.forget(changes.iter().map(|&v| Var(v)));
            let t = self.open_target(true);
            self.breaks.push(t);
            self.crossed.push(Vec::new());
            self.c.enter();
            self.loops += 1;
            let mut g = Guard::default();
            let slopes = l.inside.slopes;
            let before = core::mem::replace(&mut self.furthest, usize::MAX);
            let mut gone = !l.late && self.asks(l.on, t)?;
            if !gone {
                gone = self.body(l.body, &mut g, slopes)?;
            }
            if !gone {
                if let Some(step) = l.step {
                    self.value(step)?;
                }
                if l.late {
                    self.asks(l.on, t)?;
                }
            }
            let leaves = self.furthest <= t;
            self.furthest = self.furthest.min(before);
            if !leaves && !(self.stage == Stage::Pixel && l.inside.busy) {
                let at = l.on.map_or(self.p.stmt(l.body).at, |e| self.p.expr(e).at);
                return Err(self.report.error(at, 3696, format_args!("infinite loop detected - loop never exits")));
            }
            self.end(g);
            self.loops -= 1;
            let closed = self.c.leave();
            let crossed = self.crossed.pop().unwrap_or_default();
            self.breaks.pop();
            let more: Vec<u32> = closed.1.variables().filter(|v| v.0 < there && self.c.knows(*v)).map(|v| v.0).collect();
            if !more.is_empty() {
                self.restore(mark);
                changes.extend(more);
                continue;
            }
            self.c.finish_loop(closed);
            self.close_target(t);
            for t in crossed {
                if !self.jumped.contains(&t) {
                    self.jumped.push(t);
                }
            }
            self.survivors.clear();
            return Ok(false);
        }
    }

    /// Leaves the loop where its condition fails. True: that is always.
    fn asks(&mut self, on: Option<E>, t: usize) -> Got<bool> {
        let Some(on) = on else { return Ok(false) };
        let on = self.single(on)?;
        match self.c.known(on) {
            Some(0) => {
                self.jump(t);
                Ok(true)
            }
            Some(_) => Ok(false),
            None => {
                let not = self.c.not(on);
                self.c.enter();
                self.jump(t);
                let closed = self.c.leave();
                self.c.finish_if(not, closed, None);
                Ok(false)
            }
        }
    }

    // ---- Trying ----

    fn saved(&self) -> Saved {
        Saved { code: self.c.mark(), targets: self.targets.len(), jumped: self.jumped.clone(), crossed: self.crossed.iter().map(Vec::len).collect(), breaks: self.breaks.len(), nexts: self.nexts.len(), frames: self.frames.len(), loops: self.loops, mask: self.c.mask, depth: self.depth }
    }

    fn restore(&mut self, s: Saved) {
        self.c.back(s.code);
        self.c.mask = s.mask;
        self.targets.truncate(s.targets);
        self.jumped = s.jumped;
        self.crossed.truncate(s.crossed.len());
        for (list, n) in self.crossed.iter_mut().zip(s.crossed) {
            list.truncate(n);
        }
        self.breaks.truncate(s.breaks);
        self.nexts.truncate(s.nexts);
        self.frames.truncate(s.frames);
        (self.loops, self.depth) = (s.loops, s.depth);
        self.survivors.clear();
        // What was made since is gone: registers' numbers, and variables' homes.
        let values = self.c.shader.values.len() as u32;
        self.stated.split_off(&values);
        self.reads.split_off(&values);
        self.masks.split_off(&values);
        let vars = self.c.shader.vars.len() as u32;
        self.homes.retain(|_, h| !matches!(h, Home::Vars(n) if *n >= vars));
    }

    // ---- Variables ----

    /// Variables of the form for a value of type `t`.
    /// `whose`: the variable that has no value yet.
    pub fn new_vars(&mut self, t: Ty, at: Span, whose: Option<V>) -> Got<u32> {
        let scalars = self.scalars(t);
        let first = self.c.shader.vars.len();
        if first + scalars.len() > opos_shader::check::VALUES * 3 / 4 {
            return Err(self.report.error(at, 3511, format_args!("the shader is too complex: too many variables")));
        }
        let n = whose.map(|v| self.c.unset.new(v));
        let mut nothing: Vec<Value> = Vec::new();
        for s in scalars {
            let t = crate::check::known::form(s);
            let first = match n {
                Some(n) => match nothing.iter().find(|&&v| self.c.ty(v) == t) {
                    Some(&v) => v,
                    None => {
                        let v = self.c.nothing(t, n);
                        nothing.push(v);
                        v
                    }
                },
                None => self.c.zero(t),
            };
            self.c.fresh(first, self.loops > 0);
        }
        Ok(first as u32)
    }

    /// Makes a variable where it is declared.
    pub fn new_home(&mut self, v: V, value: Option<Vals>) -> Got<()> {
        let var = self.p.var(v);
        if self.moved.contains(&v) {
            let at = self.memory_of(v)?;
            self.homes.insert(v, Home::Memory(Memory::Scratch, at));
            if let Some(value) = value {
                let mask = self.c.mask.take();
                let place = self.path_of(v)?;
                self.store(&place, &value);
                self.c.mask = mask;
            }
            return Ok(());
        }
        let first = match value {
            None => self.new_vars(var.ty, var.at, (var.role != Role::Static).then_some(v))?,
            Some(value) => {
                let first = self.c.shader.vars.len() as u32;
                for v in value {
                    let t = self.c.ty(v);
                    let to = self.c.var(t);
                    self.c.fill(to, v);
                }
                first
            }
        };
        self.homes.insert(v, Home::Vars(first));
        Ok(())
    }

    /// The bytes a variable has in the shader's own memory.
    fn memory_of(&mut self, v: V) -> Got<u32> {
        if let Some(&at) = self.memory.get(&v) {
            return Ok(at);
        }
        let (at, size) = (self.c.shader.scratch, super::layout::size(&self.p.types, self.p.var(v).ty));
        if at.saturating_add(size) > opos_shader::check::SCRATCH {
            return Err(self.report.error(self.p.var(v).at, 3511, format_args!("arrays that are indexed while the shader runs take too much memory")));
        }
        self.c.shader.scratch = at + size;
        self.memory.insert(v, at);
        Ok(at)
    }

    // ---- Calls ----

    /// Whether every way through these statements ends with `return`.
    fn returns_all(&self, all: &[S]) -> bool {
        all.iter().any(|&s| match &self.p.stmt(s).kind {
            Do::Return(_) => true,
            Do::Block(all) => self.returns_all(all),
            Do::If { then, other: Some(other), .. } => self.returns_all(&[*then]) && self.returns_all(&[*other]),
            Do::Switch { cases, .. } => cases.iter().any(|c| c.labels.contains(&None)) && cases.iter().all(|c| self.returns_all(&c.body)),
            Do::Loop { on, body, .. } => on.is_none_or(|e| self.p.expr(e).known.as_ref().is_some_and(|k| k[0] != 0)) && !self.breaks_out(*body),
            _ => false,
        })
    }

    fn breaks_out(&self, s: S) -> bool {
        match &self.p.stmt(s).kind {
            Do::Break => true,
            Do::Block(all) => all.iter().any(|&s| self.breaks_out(s)),
            Do::If { then, other, .. } => self.breaks_out(*then) || other.is_some_and(|s| self.breaks_out(s)),
            _ => false,
        }
    }

    /// The function's statements, with its parameters in place: its result.
    pub fn inline(&mut self, f: F) -> Got<Vals> {
        let p = self.p;
        let function = p.function(f);
        let Some(body) = &function.body else { return Err(Stop) };
        if function.ty != Ty::VOID {
            let ends = match self.returns.get(&f) {
                Some(&r) => r,
                None => self.returns_all(body),
            };
            self.returns.insert(f, ends);
            if !ends {
                let name = self.names.str(function.name);
                return Err(self.report.error(function.at, 3507, format_args!("'{name}': Not all control paths return a value")));
            }
        }
        let result = self.new_vars(function.ty, function.at, None)?;
        let target = self.open_target(false);
        self.frames.push(Frame { function: f, result, target });
        // Jumps inside of it stay inside.
        let (breaks, nexts) = (core::mem::take(&mut self.breaks), core::mem::take(&mut self.nexts));
        let before = core::mem::take(&mut self.jumped);
        let went = self.list(body);
        self.jumped = before;
        (self.breaks, self.nexts) = (breaks, nexts);
        self.frames.pop();
        self.close_target(target);
        self.survivors.clear();
        went?;
        Ok(self.vals(result, p.types.leaves(function.ty)))
    }

    pub fn call(&mut self, at: Span, f: F, args: &[E]) -> Got<Vals> {
        let p = self.p;
        let function = p.function(f);
        if self.frames.iter().any(|x| x.function == f) {
            let (name, profile) = (self.names.str(function.name), &self.entry.profile);
            return Err(self.report.error(function.at, 3500, format_args!("'{name}': recursive functions not allowed in {profile}")));
        }
        if function.body.is_none() {
            let name = self.names.str(function.name);
            if function.owner.is_some() && self.model.0 < 5 {
                let profile = self.profile;
                return Err(self.report.error(at, 3544, format_args!("abstract interfaces not supported on {profile}, interface references must resolve to specific instances")));
            }
            return Err(self.report.error(at, 3510, format_args!("function '{name}' missing implementation")));
        }
        // All arguments first: they may call the same function.
        let mut taken: Vec<(V, Place)> = Vec::new();
        let mut back: Vec<(V, E)> = Vec::new();
        for (&v, &e) in function.params.iter().zip(args) {
            let var = p.var(v);
            let (takes, gives) = match var.role {
                Role::Parameter { takes, gives } => (takes, gives),
                _ => (true, false),
            };
            if !gives {
                taken.push((v, self.argument(e)?));
                continue;
            }
            // A constant object's method works on a copy.
            let inner = match p.expr(e).kind {
                What::Convert(inner) if p.expr(e).ty == var.ty => inner,
                _ => e,
            };
            if takes {
                let place = self.path(inner)?;
                let value = self.load_place(&place);
                let value = self.converted(p.expr(inner).ty, var.ty, value);
                taken.push((v, Place::values(var.ty, value)));
            }
            if p.expr(inner).place {
                back.push((v, inner));
            }
        }
        for &v in &function.params {
            match taken.iter().position(|t| t.0 == v) {
                None => self.new_home(v, None)?,
                Some(k) => {
                    let place = taken.swap_remove(k).1;
                    if p.var(v).changed || self.moved.contains(&v) || matches!(p.var(v).role, Role::Parameter { gives: true, .. }) {
                        let value = self.load_place(&place);
                        self.new_home(v, Some(value))?;
                    } else {
                        self.homes.insert(v, Home::Place(place));
                    }
                }
            }
        }
        let result = self.inline(f)?;
        for &v in function.params.iter().filter(|&&v| matches!(p.var(v).role, Role::Parameter { takes: false, gives: true })) {
            let from = self.path_of(v)?;
            if self.load_place(&from).iter().any(|&x| self.c.unset.of(x).is_some_and(|n| self.c.unset.all[n].0 == v)) {
                let (name, param) = (self.names.str(function.name), self.names.str(p.var(v).name));
                return Err(self.report.error(p.var(v).at, 3508, format_args!("'{name}': output parameter '{param}' not completely initialized")));
            }
        }
        // Like fxc: where they stand is worked out anew, after the call.
        for (v, to) in back {
            let place = self.target(to)?;
            if matches!(place.root, Root::Vars | Root::Memory { .. } | Root::Texel { .. }) {
                let from = self.path_of(v)?;
                let value = self.load_place(&from);
                let value = self.converted(p.var(v).ty, p.expr(to).ty, value);
                self.store(&place, &value);
            }
        }
        Ok(result)
    }

    /// The value of an argument that is not written; where it stands in a
    /// place that nobody writes, it stays there.
    fn argument(&mut self, e: E) -> Got<Place> {
        let x = self.p.expr(e);
        if self.p.types.object(x.ty).is_some_and(|o| o.kind.is_patch()) {
            return self.path(e);
        }
        let path = matches!(x.kind, What::Variable(_) | What::Member(..) | What::Index(..));
        if path && x.known.is_none() && self.p.types.leaves(x.ty) > 16 {
            let place = self.path(e)?;
            if matches!(place.root, Root::Values(_) | Root::Known(_) | Root::Vertices { .. } | Root::Resource { .. } | Root::Memory { on: Memory::Root(_), .. }) || self.is_constant(&place) {
                return Ok(place);
            }
            let value = self.load_place(&place);
            return Ok(Place::values(x.ty, value));
        }
        if let Some(k) = &x.known {
            return Ok(Place::new(x.ty, Root::Known(k.clone()), 0));
        }
        let value = self.value(e)?;
        Ok(Place::values(x.ty, value))
    }
}

struct Saved {
    code: super::code::Mark,
    targets: usize,
    jumped: Vec<usize>,
    crossed: Vec<usize>,
    breaks: usize,
    nexts: usize,
    frames: usize,
    loops: usize,
    mask: Option<Value>,
    depth: u32,
}
