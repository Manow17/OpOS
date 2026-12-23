//! Codecs that keep to the specification but are wired at random, checked
//! against a plain search and the tracer.

use super::check;
use super::sim::*;

/// xorshift64*: numbers that look random and are the same each time.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    pub fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    /// True once in `n` times.
    pub fn once_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }
}

/// The least widgets of a path from this node back to a converter of the
/// same sort, by trying them all.
fn distance(sim: &Sim, at: u32, digital: u32, left: u32) -> Option<u32> {
    let node = &sim.nodes[at as usize];
    match node.kind() {
        0 => (node.parameters[9] & DIGITAL == digital).then_some(1),
        2 | 3 if left > 0 => nearest(sim, at, digital, left),
        _ => None,
    }
}

fn nearest(sim: &Sim, at: u32, digital: u32, left: u32) -> Option<u32> {
    let sources = sim.nodes[at as usize].sources();
    sources.into_iter().filter_map(|s| distance(sim, s, digital, left - 1)).min().map(|d| d + 1)
}

fn wire(rng: &mut Rng) -> Sim {
    let mut sim = Sim::new();
    if rng.once_in(3) {
        sim.nodes[1].parameters[0x0F] |= EPSS;
    }
    sim.wake = Some(u64::from(rng.below(5_000)));
    let count = 3 + rng.below(20);
    for _ in 0..count {
        let sort = if rng.once_in(4) { DIGITAL } else { 0 };
        let own = sort | STEREO | if rng.once_in(2) { POWER } else { 0 };
        // Any node is a source, itself and those not there yet included.
        // Each once in a list, or a sound would come through twice.
        let mut entries: Vec<u32> = (0..1 + rng.below(6)).map(|_| 2 + rng.below(count)).collect();
        entries.sort();
        entries.dedup();
        if rng.once_in(2) {
            entries.reverse();
        }
        let kind = rng.below(5);
        let node = match kind {
            0 | 1 => sim.widget(0, own, &[]),
            2 | 3 => sim.widget(kind, own, &entries),
            _ => {
                let device = [0, 1, 2, 4, 5, 10][rng.below(6) as usize];
                let pin = rng.next() & (IN | OUT | PRESENCE | HP_DRIVE | EAPD | TRIGGER);
                let config = config(rng.below(4), device, rng.below(16), rng.below(16));
                sim.pin(own, pin, config, &entries)
            }
        };
        for side in [IN_AMP, OUT_AMP] {
            // A mixer needs its input amplifiers to keep others out.
            if rng.once_in(2) || kind == 2 && side == IN_AMP {
                let steps = rng.below(128);
                sim.amplifier(node, side, rng.below(16), steps, rng.below(steps + 1));
            }
        }
    }
    sim
}

#[test]
fn wired_at_random() {
    let mut rng = Rng(0x0DA7_5EED_0000_0001);
    let (mut played, mut longest) = (0, 0);
    for case in 0..6_000 {
        let mut sim = wire(&mut rng);
        let outputs = check(&mut sim);
        played += outputs.len();
        for (at, node) in sim.nodes.iter().enumerate().filter(|(_, n)| n.kind() == 4) {
            let device = node.config >> 20 & 15;
            let ours = node.parameters[0x0C] & OUT != 0 && node.config >> 30 != 1 && device != 10;
            let way = if ours { nearest(&sim, at as u32, node.parameters[9] & DIGITAL, 6) } else { None };
            let listed = outputs.iter().find(|o| usize::from(o.pin) == at);
            match (way, listed) {
                // Shortest: as many verbs route it as widgets are on the way.
                (Some(way), Some(output)) => {
                    longest = longest.max(way);
                    assert_eq!(output.length() as u32, way, "case {case}, pin {at}");
                }
                (None, Some(output)) => assert!(output.length() > 7, "case {case}, pin {at}"),
                (Some(_), None) => {
                    // Only as a further channel of one that is listed.
                    let association = node.config >> 4 & 15;
                    assert!((1..15).contains(&association), "case {case}: pin {at} is missing");
                    let same = |o: &&crate::Output| sim.nodes[usize::from(o.pin)].config >> 4 & 15 == association;
                    assert!(outputs.iter().any(|o| same(&o)), "case {case}: pin {at} is missing");
                }
                (None, None) => {}
            }
        }
    }
    assert!(played > 2_000 && longest >= 4, "{played} outputs, the longest path {longest}");
}
