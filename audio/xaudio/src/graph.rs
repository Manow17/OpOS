//! The voices and who sends to whom, and the checks of what a voice may be
//! told.

use crate::source::Source;
use crate::{Effect, Error, Filter, Format, MAX_CHANNELS, NO_PITCH, NO_RESAMPLING, QUANTUM, RATES, RATIOS, Route, Set, USE_FILTER, Voice};
use alloc::boxed::Box;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Source { flags: u32 },
    Submix { stage: u32 },
    Master,
}

/// A voice.
pub struct Node {
    kind: Kind,
    channels: u32,
    rate: u32,
    effects: Vec<Box<dyn Effect>>,
    routes: Vec<Route>,
    /// A source voice's queue.
    pub source: Option<Source>,
}

/// A [`Set`] that was found right, with all it needs.
pub enum Change {
    Outputs(Vec<Route>),
    Ratio(f32),
    Parameters { index: usize, bytes: Vec<u8> },
    Start,
    Stop,
    ExitLoop,
}

impl Node {
    fn new(kind: Kind, channels: u32, rate: u32, effects: Vec<Box<dyn Effect>>, master: Option<Voice>) -> Result<Node, Error> {
        if !(1..=MAX_CHANNELS).contains(&channels) || !RATES.contains(&rate) {
            return Err(Error::Invalid);
        }
        // Each effect takes what the one before it gives.
        let mut last = channels;
        for e in &effects {
            let (from, to) = e.channels();
            if from != last || !(1..=MAX_CHANNELS).contains(&to) {
                return Err(Error::Invalid);
            }
            last = to;
        }
        let routes = master.map(|to| Route { to, filter: false }).into_iter().collect();
        Ok(Node { kind, channels, rate, effects, routes, source: None })
    }

    pub fn master(channels: u32, rate: u32) -> Result<Node, Error> {
        Node::new(Kind::Master, channels, rate, Vec::new(), None)
    }

    pub fn submix(channels: u32, rate: u32, stage: u32, effects: Vec<Box<dyn Effect>>, master: Voice) -> Result<Node, Error> {
        Node::new(Kind::Submix { stage }, channels, rate, effects, Some(master))
    }

    pub fn source(format: &Format, flags: u32, max_ratio: f32, effects: Vec<Box<dyn Effect>>, master: Voice) -> Result<Node, Error> {
        if !RATIOS.contains(&max_ratio) {
            return Err(Error::Invalid);
        }
        let mut n = Node::new(Kind::Source { flags }, format.channels, format.rate, effects, Some(master))?;
        n.source = Some(Source::new(format, max_ratio));
        Ok(n)
    }

    /// Channels after the effects.
    fn out_channels(&self) -> u32 {
        self.effects.last().map_or(self.channels, |e| e.channels().1)
    }

    fn effect(&self, index: u32) -> Result<usize, Error> {
        let i = index as usize;
        if i < self.effects.len() { Ok(i) } else { Err(Error::Invalid) }
    }
}

/// The voices there are, in the order they were made.
#[derive(Default)]
pub struct Voices {
    nodes: Vec<(Voice, Node)>,
    /// The last number given.
    last: u32,
}

impl Voices {
    pub fn add(&mut self, node: Node) -> Voice {
        self.last += 1;
        let voice = Voice(self.last);
        self.nodes.push((voice, node));
        voice
    }

    pub fn remove(&mut self, voice: Voice) -> Result<(), Error> {
        self.get(voice)?;
        if self.nodes.iter().any(|(_, n)| n.routes.iter().any(|r| r.to == voice)) {
            return Err(Error::InUse);
        }
        self.nodes.retain(|(v, _)| *v != voice);
        Ok(())
    }

    pub fn get(&self, voice: Voice) -> Result<&Node, Error> {
        self.nodes.iter().find(|(v, _)| *v == voice).map(|(_, n)| n).ok_or(Error::NoVoice)
    }

    fn get_mut(&mut self, voice: Voice) -> Result<&mut Node, Error> {
        self.nodes.iter_mut().find(|(v, _)| *v == voice).map(|(_, n)| n).ok_or(Error::NoVoice)
    }

    pub fn source(&mut self, voice: Voice) -> Result<&mut Source, Error> {
        self.get_mut(voice)?.source.as_mut().ok_or(Error::WrongVoice)
    }

    pub fn sources(&mut self) -> impl Iterator<Item = (Voice, &mut Source)> {
        self.nodes.iter_mut().filter_map(|(v, n)| Some((*v, n.source.as_mut()?)))
    }

    pub fn master(&self) -> Option<Voice> {
        self.nodes.iter().find(|(_, n)| n.kind == Kind::Master).map(|(v, _)| *v)
    }

    /// How long `samples` of the master last (without one: a pass).
    pub fn seconds(&self, samples: usize) -> f64 {
        match self.master().and_then(|m| self.get(m).ok()) {
            Some(m) => samples as f64 / f64::from(m.channels) / f64::from(m.rate),
            None => 1.0 / QUANTUM as f64,
        }
    }

    /// Whether `voice` may be told `what`; None: it may, and nothing of it
    /// is kept, as this engine is silent.
    pub fn check(&self, voice: Voice, what: &Set) -> Result<Option<Change>, Error> {
        let n = self.get(voice)?;
        let allowed = match what {
            Set::Outputs(_) | Set::Matrix { .. } | Set::Filter(_) | Set::OutputFilter(..) => n.kind != Kind::Master,
            Set::Ratio(_) | Set::Start | Set::Stop { .. } | Set::ExitLoop => n.source.is_some(),
            Set::Volume(_) | Set::Channels(_) | Set::Effect { .. } | Set::Parameters { .. } => true,
        };
        if !allowed {
            return Err(Error::WrongVoice);
        }
        let valid = |ok: bool| if ok { Ok(None) } else { Err(Error::Invalid) };
        match *what {
            Set::Outputs(routes) => {
                self.check_routes(n, routes)?;
                Ok(Some(Change::Outputs(routes.to_vec())))
            }
            Set::Matrix { to, from, into, gains } => {
                let to = match (to, &n.routes[..]) {
                    (Some(to), routes) if routes.iter().any(|r| r.to == to) => to,
                    (None, [only]) => only.to,
                    _ => return Err(Error::Invalid),
                };
                let right = from == n.out_channels() && into == self.get(to)?.channels;
                valid(right && gains.len() == (from * into) as usize && gains.iter().all(|g| g.is_finite()))
            }
            Set::Volume(v) => valid(v.is_finite()),
            Set::Channels(gains) => valid(gains.len() == n.channels as usize && gains.iter().all(|g| g.is_finite())),
            Set::Ratio(r) => match n.kind {
                Kind::Source { flags } if flags & (NO_PITCH | NO_RESAMPLING) != 0 => Err(Error::WrongVoice),
                _ if r.is_nan() => Err(Error::Invalid),
                _ => Ok(Some(Change::Ratio(r))),
            },
            Set::Filter(f) => match n.kind {
                Kind::Source { flags } if flags & USE_FILTER == 0 => Err(Error::WrongVoice),
                _ => valid(right_filter(&f)),
            },
            Set::OutputFilter(to, f) => match n.routes.iter().find(|r| r.to == to) {
                Some(r) if !r.filter => Err(Error::WrongVoice),
                Some(_) => valid(right_filter(&f)),
                None => Err(Error::Invalid),
            },
            Set::Effect { index, .. } => n.effect(index).map(|_| None),
            Set::Parameters { index, bytes } => Ok(Some(Change::Parameters { index: n.effect(index)?, bytes: bytes.to_vec() })),
            Set::Start => Ok(Some(Change::Start)),
            Set::Stop { .. } => Ok(Some(Change::Stop)),
            Set::ExitLoop => Ok(Some(Change::ExitLoop)),
        }
    }

    /// Outputs are the master and submix voices of a later stage, each
    /// once and all of one rate.
    fn check_routes(&self, n: &Node, routes: &[Route]) -> Result<(), Error> {
        let mut rate = None;
        for (i, r) in routes.iter().enumerate() {
            let to = self.get(r.to)?;
            let later = match (n.kind, to.kind) {
                (_, Kind::Source { .. }) => false,
                (Kind::Submix { stage }, Kind::Submix { stage: next }) => next > stage,
                _ => true,
            };
            let once = routes[..i].iter().all(|o| o.to != r.to);
            if !later || !once || *rate.get_or_insert(to.rate) != to.rate {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }

    /// Does what [`check`](Voices::check) allowed. Since then the graph may
    /// have changed: a voice that has gone is passed over, and so are
    /// outputs of which one has gone.
    pub fn apply(&mut self, voice: Voice, change: Change) {
        if let Change::Outputs(routes) = &change
            && routes.iter().any(|r| self.get(r.to).is_err())
        {
            return;
        }
        let Ok(n) = self.get_mut(voice) else { return };
        match (change, &mut n.source) {
            (Change::Outputs(routes), _) => n.routes = routes,
            (Change::Parameters { index, bytes }, _) => n.effects[index].parameters(&bytes),
            (Change::Ratio(r), Some(s)) => s.set_ratio(r),
            (Change::Start, Some(s)) => s.running = true,
            (Change::Stop, Some(s)) => s.running = false,
            (Change::ExitLoop, Some(s)) => s.exit_loop(),
            (_, None) => {}
        }
    }
}

fn right_filter(f: &Filter) -> bool {
    // Low, band, high pass, notch and the two of one pole.
    f.kind <= 5 && (0.0..=1.0).contains(&f.frequency) && f.one_over_q > 0.0 && f.one_over_q <= 1.5
}
