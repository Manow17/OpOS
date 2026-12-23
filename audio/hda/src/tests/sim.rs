//! A simulated codec: nodes built from parameters, which keep their settings
//! and answer verbs as the specification says. It is on purpose of the
//! nastiest kind that is allowed: after a reset every pin is on, no amplifier
//! is muted and every widget sleeps; a widget forgets its settings when it
//! goes to D3 (4.5.8.1); waking takes time, and until then settings are lost.
//! What a careful driver would not send is written down in `faults`.

use crate::{Link, Verb};

/// Bits of the widget capabilities (7.3.4.6), written out once more here so
/// that a slip in the crate's own constants does not hide.
pub const STEREO: u32 = 0x001;
pub const IN_AMP: u32 = 0x002;
pub const OUT_AMP: u32 = 0x004;
pub const OWN_AMP: u32 = 0x008;
pub const OWN_FORMAT: u32 = 0x010;
pub const STRIPE: u32 = 0x020;
pub const UNSOL: u32 = 0x080;
pub const LIST: u32 = 0x100;
pub const DIGITAL: u32 = 0x200;
pub const POWER: u32 = 0x400;

/// Pin capabilities (7.3.4.9).
pub const PRESENCE: u32 = 0x0004;
pub const TRIGGER: u32 = 0x0002;
pub const HP_DRIVE: u32 = 0x0008;
pub const OUT: u32 = 0x0010;
pub const IN: u32 = 0x0020;
pub const HDMI: u32 = 0x0080;
pub const EAPD: u32 = 0x1_0000;
pub const DP: u32 = 0x100_0000;

/// PCM parameter: 44.1, 48, 96 and 192 kHz; 16, 24 and 32 bits.
pub const PCM: u32 = 0x001A_0560;

pub const EPSS: u32 = 1 << 31;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Class {
    /// No such node.
    Hole,
    Root,
    Group,
    Widget(u32),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub class: Class,
    pub parameters: [u32; 0x20],
    /// Raw list entries, the range mark in bit 7 or 15.
    pub entries: Vec<u32>,
    pub config: u32,
    pub sense: u32,
    pub set: Settings,
    pub power_set: u32,
    pub power_actual: u32,
    pub power_error: bool,
    /// How many times it will not go to D0 when told to (PS-Error).
    pub refusals: u32,
    /// When a wake that is under way will be done.
    awake_at: Option<u64>,
}

/// What a reset, or sleep, brings back to its default.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub select: usize,
    /// [left, right] as (mute, gain).
    pub output: [(bool, u32); 2],
    pub inputs: [[(bool, u32); 2]; 16],
    pub format: u32,
    pub stream: u32,
    pub digital: u32,
    pub pin: u32,
    pub eapd: u32,
    pub stripe: u32,
    pub channels: u32,
    pub unsolicited: u32,
}

impl Node {
    fn defaults(&self) -> Settings {
        let zero = |id: usize| (false, self.parameters[id] & 0x7F);
        Settings {
            select: self.sources().len().saturating_sub(1),
            output: [zero(0x12); 2],
            inputs: [[zero(0x0D); 2]; 16],
            format: 0,
            stream: 0,
            digital: 0,
            pin: if self.class == Class::Widget(4) { 0xE0 } else { 0 },
            eapd: 2,
            stripe: 1,
            channels: 7,
            unsolicited: 0,
        }
    }

    pub fn has(&self, capability: u32) -> bool {
        self.parameters[9] & capability != 0
    }

    pub fn kind(&self) -> u32 {
        match self.class {
            Class::Widget(kind) => kind,
            _ => 0xFF,
        }
    }

    pub fn long(&self) -> bool {
        self.parameters[0x0E] & 0x80 != 0
    }

    /// The connection list with its ranges spelled out.
    pub fn sources(&self) -> Vec<u32> {
        let mark = if self.long() { 0x8000 } else { 0x80 };
        let mut all: Vec<u32> = Vec::new();
        for &entry in &self.entries {
            if entry & mark == 0 {
                all.push(entry);
            } else {
                let end = entry & (mark - 1);
                all.extend(all.last().map_or(end, |start| start + 1)..=end);
            }
        }
        all
    }
}

#[derive(Clone, Debug)]
pub struct Sim {
    pub nodes: Vec<Node>,
    pub verbs: u64,
    pub time: u64,
    pub faults: Vec<String>,
    /// Verbs answered before the codec falls silent for ever.
    pub answers: u64,
    /// The one verb (counted from 1) that is lost.
    pub lose: u64,
    /// How long waking takes, us; None: it never ends.
    pub wake: Option<u64>,
    last_was_reset: bool,
}

impl Sim {
    /// A codec with one audio function group, node 1, whose widgets start
    /// at node 2.
    pub fn new() -> Sim {
        let mut sim = Sim {
            nodes: Vec::new(),
            verbs: 0,
            time: 0,
            faults: Vec::new(),
            answers: u64::MAX,
            lose: 0,
            wake: Some(3_000),
            last_was_reset: false,
        };
        let root = sim.add(Class::Root);
        root.parameters[0] = 0x1234_5678;
        root.parameters[2] = 0x0010_0203;
        root.parameters[4] = 0x0001_0001;
        let group = sim.add(Class::Group);
        group.parameters[4] = 0x0002_0000;
        group.parameters[5] = 1;
        group.parameters[0x0A] = PCM;
        group.parameters[0x0B] = 1;
        group.parameters[0x0F] = 0b1001;
        sim
    }

    fn add(&mut self, class: Class) -> &mut Node {
        let mut node = Node {
            class,
            parameters: [0; 0x20],
            entries: Vec::new(),
            config: 0,
            sense: 0,
            set: Settings {
                select: 0,
                output: [(false, 0); 2],
                inputs: [[(false, 0); 2]; 16],
                format: 0,
                stream: 0,
                digital: 0,
                pin: 0,
                eapd: 0,
                stripe: 0,
                channels: 0,
                unsolicited: 0,
            },
            power_set: 3,
            power_actual: 3,
            power_error: false,
            refusals: 0,
            awake_at: None,
        };
        node.set = node.defaults();
        // The firmware played something and left it so.
        node.set.stream = 0x10;
        self.nodes.push(node);
        self.nodes.last_mut().unwrap()
    }

    /// Adds a widget: its type, its capabilities (LIST is added where there
    /// are sources) and short-form entries. Gives its node.
    pub fn widget(&mut self, kind: u32, capabilities: u32, entries: &[u32]) -> u32 {
        let list = if entries.is_empty() { 0 } else { LIST };
        let node = self.add(Class::Widget(kind));
        node.parameters[9] = kind << 20 | capabilities | list;
        node.parameters[0x0E] = entries.len() as u32;
        node.entries = entries.to_vec();
        self.nodes[1].parameters[4] += 1;
        self.nodes.len() as u32 - 1
    }

    /// Adds an analog stereo converter without an amplifier.
    pub fn converter(&mut self) -> u32 {
        self.widget(0, STEREO, &[])
    }

    /// Adds a stereo pin; `config` as in [`config`].
    pub fn pin(&mut self, capabilities: u32, pin: u32, config: u32, entries: &[u32]) -> u32 {
        let node = self.widget(4, STEREO | capabilities, entries);
        self.nodes[node as usize].parameters[0x0C] = pin;
        self.nodes[node as usize].config = config;
        node
    }

    /// Gives a widget amplifiers of its own: gain steps of `step` quarter dB
    /// (less one), the highest setting, the one for 0 dB; with mute.
    pub fn amplifier(&mut self, node: u32, side: u32, step: u32, steps: u32, zero: u32) {
        let node = &mut self.nodes[node as usize];
        node.parameters[9] |= OWN_AMP | side;
        node.parameters[if side == IN_AMP { 0x0D } else { 0x12 }] = 1 << 31 | step << 16 | steps << 8 | zero;
    }

    pub fn node(&mut self, node: u32) -> &mut Node {
        &mut self.nodes[node as usize]
    }

    /// The power state a node really is in: no better than its group's, nor
    /// than that of a power widget that lists it (7.2.3.6).
    pub fn state(&self, node: usize) -> u32 {
        let listed = |w: &&Node| w.kind() == 5 && w.sources().contains(&(node as u32));
        let over = self.nodes.iter().filter(listed).map(|w| w.power_actual).max().unwrap_or(0);
        let group = self.nodes[1].power_actual.max(over);
        let own = &self.nodes[node];
        match own.class {
            Class::Widget(_) if own.has(POWER) || own.kind() == 5 || self.nodes[1].parameters[0x0F] & EPSS != 0 => {
                own.power_actual.max(group)
            }
            _ => group,
        }
    }

    /// A widget's amplifier capabilities: its own, or else its group's.
    pub fn gains(&self, at: usize, id: usize) -> u32 {
        let of = if self.nodes[at].has(OWN_AMP) { at } else { 1 };
        self.nodes[of].parameters[id]
    }

    fn fault(&mut self, verb: u32, what: &str) {
        self.faults.push(format!("{verb:07x}: {what}"));
    }

    fn set_power(&mut self, at: usize, state: u32) {
        let (time, wake) = (self.time, self.wake);
        let node = &mut self.nodes[at];
        node.power_set = state;
        node.power_error = state == 0 && node.refusals > 0;
        if node.power_error {
            node.refusals -= 1;
        } else if state == 0 {
            if node.power_actual != 0 && node.awake_at.is_none() {
                node.awake_at = Some(wake.map_or(u64::MAX, |w| time + w));
            }
        } else {
            node.power_actual = state;
            node.awake_at = None;
            if state == 3 && matches!(node.class, Class::Widget(_)) {
                let unsolicited = node.set.unsolicited;
                node.set = Settings { unsolicited, ..node.defaults() };
            }
        }
    }

    fn reset(&mut self, twice: bool) {
        let extended = self.nodes[1].parameters[0x0F] & EPSS != 0;
        for node in &mut self.nodes[1..] {
            let kept = node.set.clone();
            node.set = node.defaults();
            if extended && !twice {
                node.set = Settings { stream: 0, ..kept };
            }
            node.power_set = 3;
            node.power_actual = 3;
            node.awake_at = None;
        }
    }

    /// Answers a verb the way 7.3.3 describes it.
    fn answer(&mut self, bits: u32) -> u32 {
        let at = (bits >> 20) as usize;
        if at >= self.nodes.len() || self.nodes[at].class == Class::Hole {
            self.fault(bits, "no such node");
            return 0;
        }
        let was_reset = core::mem::replace(&mut self.last_was_reset, bits & 0xF_FF00 == 0x7_FF00);
        let (class, kind) = (self.nodes[at].class, self.nodes[at].kind());
        let (id, payload) = (bits >> 8 & 0xFFF, bits & 0xFF);
        // What is answered in every power state.
        match id {
            0xF00 => return self.parameter(bits, at, payload),
            0xF02 => return self.entries(bits, at, payload as usize),
            0xF1C if kind == 4 => return self.nodes[at].config,
            0xF05 => {
                let node = &self.nodes[at];
                return u32::from(node.power_error) << 8 | self.state(at) << 4 | node.power_set;
            }
            0x705 => {
                let own = class == Class::Group || kind == 5 || self.nodes[at].has(POWER);
                if !own && self.nodes[1].parameters[0x0F] & EPSS == 0 {
                    self.fault(bits, "no power control");
                }
                if payload != 0 && payload != 3 {
                    self.fault(bits, "a power state nobody offered");
                }
                self.set_power(at, payload);
                return 0;
            }
            0x7FF => {
                if class != Class::Group {
                    self.fault(bits, "only a group can be reset");
                }
                self.reset(was_reset);
                return 0;
            }
            _ => {}
        }
        if self.state(at) != 0 {
            self.fault(bits, "the node sleeps");
            return 0;
        }
        match bits >> 16 & 15 {
            0x3 => self.set_amplifier(bits, at),
            0x2 => {
                let word = bits & 0xFFFF;
                let known = word & 0x8080 == 0 && word >> 11 & 7 <= 3 && matches!(word >> 4 & 7, 1 | 3 | 4);
                if kind != 0 || !known {
                    self.fault(bits, "no converter, or no such format");
                }
                self.nodes[at].set.format = word;
                0
            }
            _ => self.setting(bits, at, id, payload),
        }
    }

    fn setting(&mut self, bits: u32, at: usize, id: u32, payload: u32) -> u32 {
        let node = &mut self.nodes[at];
        let kind = node.kind();
        let sources = node.sources().len();
        let pin = if kind == 4 { node.parameters[0x0C] } else { 0 };
        let wrong;
        let mut answer = 0;
        match id {
            0x701 => {
                wrong = !matches!(kind, 3 | 4) || sources < 2 || payload as usize >= sources;
                node.set.select = payload as usize;
            }
            0x706 => {
                wrong = kind != 0 || payload >> 4 != 0 && node.set.format == 0;
                node.set.stream = payload;
            }
            0x707 => {
                wrong = kind != 4 || payload & 0x40 != 0 && pin & OUT == 0 || payload & 0x80 != 0 && pin & HP_DRIVE == 0;
                node.set.pin = payload;
            }
            0x708 => {
                wrong = !node.has(UNSOL) || payload & 0x40 != 0;
                node.set.unsolicited = payload;
            }
            0xF09 => {
                wrong = pin & PRESENCE == 0;
                answer = node.sense;
            }
            0xF0C => {
                wrong = pin & EAPD == 0;
                answer = node.set.eapd;
            }
            0x70C => {
                wrong = pin & EAPD == 0 || payload > 7;
                node.set.eapd = payload;
            }
            0x70D => {
                wrong = kind != 0 || !node.has(DIGITAL);
                node.set.digital = payload;
            }
            0x724 => {
                wrong = kind != 0 || !node.has(STRIPE);
                node.set.stripe = payload;
            }
            0x72D => {
                wrong = kind != 0 || node.parameters[9] & 0xE000 == 0;
                node.set.channels = payload;
            }
            _ => wrong = true,
        }
        if wrong {
            self.fault(bits, "not for this node");
        }
        answer
    }

    fn set_amplifier(&mut self, bits: u32, at: usize) -> u32 {
        let steps = |id| self.gains(at, id) >> 8 & 0x7F;
        let (out_steps, in_steps) = (steps(0x12), steps(0x0D));
        let node = &mut self.nodes[at];
        let (output, input) = (bits & 0x8000 != 0, bits & 0x4000 != 0);
        let index = (bits >> 8 & 15) as usize;
        let value = (bits & 0x80 != 0, bits & 0x7F);
        let mut wrong = !output && !input || bits & 0x3000 != 0x3000;
        if output {
            wrong |= !node.has(OUT_AMP) || value.1 > out_steps;
            node.set.output = [value; 2];
        }
        if input {
            wrong |= !node.has(IN_AMP) || value.1 > in_steps;
            wrong |= !matches!(node.kind(), 2 | 3) || index >= node.sources().len();
            node.set.inputs[index] = [value; 2];
        }
        if wrong {
            self.fault(bits, "no such amplifier, or gain");
        }
        0
    }

    fn parameter(&mut self, bits: u32, at: usize, id: u32) -> u32 {
        let node = &self.nodes[at];
        let mut known: Vec<u32> = match node.class {
            Class::Root => vec![0, 2, 4],
            Class::Group => vec![4, 5, 0x0A, 0x0B, 0x0D, 0x0F, 0x12],
            _ => vec![9],
        };
        match node.kind() {
            0 if node.has(OWN_FORMAT) => known.extend([0x0A, 0x0B]),
            4 => known.push(0x0C),
            _ => {}
        }
        for (capability, id) in [(IN_AMP | OWN_AMP, 0x0D), (OUT_AMP | OWN_AMP, 0x12), (LIST, 0x0E)] {
            if matches!(node.class, Class::Widget(_)) && node.parameters[9] & capability == capability {
                known.push(id);
            }
        }
        let answer = node.parameters[id as usize & 0x1F];
        if !known.contains(&id) {
            self.fault(bits, "a parameter this node does not have");
        }
        answer
    }

    fn entries(&mut self, bits: u32, at: usize, index: usize) -> u32 {
        let node = &self.nodes[at];
        let (each, width) = if node.long() { (2, 16) } else { (4, 8) };
        let wrong = !node.has(LIST) || !index.is_multiple_of(each) || index >= node.entries.len();
        let answer = node.entries.iter().skip(index).take(each).enumerate().map(|(i, e)| e << (i * width)).sum();
        if wrong {
            self.fault(bits, "not in the list");
        }
        answer
    }
}

impl Link for Sim {
    fn ask(&mut self, verb: Verb) -> Option<u32> {
        self.verbs += 1;
        assert_eq!(verb.bits() >> 28, 0, "the codec's address is the driver's");
        if self.verbs > self.answers || self.verbs == self.lose {
            return None;
        }
        Some(self.answer(verb.bits()))
    }

    fn pause(&mut self, us: u32) {
        self.time += u64::from(us);
        for node in &mut self.nodes {
            if node.awake_at.is_some_and(|at| at <= self.time) {
                node.awake_at = None;
                node.power_actual = 0;
            }
        }
    }
}

/// A configuration default: how it is connected (0 jack, 1 not at all, 2
/// built in, 3 both), the device, association and sequence.
pub fn config(connected: u32, device: u32, association: u32, sequence: u32) -> u32 {
    connected << 30 | device << 20 | association << 4 | sequence
}
