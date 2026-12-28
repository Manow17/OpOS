//! What `opos-d3d-compiler` reads of a compiled shader: reflection data,
//! statistics, signatures, parts, and the listing. The containers are those
//! `opos-hlsl` makes of the shaders it is tested with; words, stretches and
//! whole parts of them are changed, most often under a right checksum.

use crate::engine::{Memory, Target, bucket, mutate, sig, variant};
use crate::rng::Rng;
use opos_d3d_compiler::listing::{Region, listing, region};
use opos_d3d_compiler::parts::{get, set, strip};
use opos_d3d_compiler::reflect::Reflection;
use opos_dxcontainer::{Container, Name, Part, write};
use opos_hlsl::{Input, compile};
use std::path::Path;

/// D3D_DISASM_*: plain, in colors with first values, with numbers and places, in hexadecimal.
const WAYS: [u32; 4] = [0, 3, 0x24, 0x80];
const PROFILES: [&str; 8] = ["ps_5_0", "ps_5_1", "vs_5_0", "cs_5_0", "gs_5_0", "hs_5_0", "ds_5_0", "ps_4_0"];

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Blobs { seeds: seeds() })]
}

struct Blobs {
    seeds: Vec<Vec<(Name, Vec<u8>)>>,
}

fn seeds() -> Vec<Vec<(Name, Vec<u8>)>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let world = std::fs::read(root.join("gpu/d3d/dxbc/windows/world.hlsl")).expect("the world");
    let mut files: Vec<_> = ["shaders", "layouts"].iter().flat_map(|f| std::fs::read_dir(root.join("win/tests/d3d/hlsl").join(f)).expect("the shaders")).map(|f| f.expect("a shader").path()).collect();
    files.sort();
    let made = files.iter().enumerate().filter_map(|(n, file)| {
        // Every third shader, and every layout.
        let stage = file.file_name()?.to_str()?.split('-').next()?;
        let own: Vec<&&str> = PROFILES.iter().filter(|p| p.starts_with(stage)).collect();
        if !own.is_empty() && !n.is_multiple_of(3) {
            return None;
        }
        let source = std::fs::read(file).ok()?;
        let mut include = |name: &str, _: bool, _: usize| (name == "world.hlsl").then(|| world.clone());
        let profile = own.first().map_or("ps_5_0", |p| **p);
        let bytes = compile(&mut Input { source: &source, name: "f", defines: &[], include: Some(&mut include), entry: "main", profile, flags: 0 }).container?;
        Some(Container::read(&bytes).ok()?.parts().map(|p| (p.name, p.data.to_vec())).collect())
    });
    let made: Vec<_> = made.collect();
    assert!(made.len() > 50, "too few shaders");
    made
}

/// Changes a few words of a part; some come from elsewhere in it.
fn change(r: &mut Rng, data: &mut Vec<u8>) {
    let words = data.len() / 4;
    if words == 0 {
        return data.extend(r.bytes_upto(16));
    }
    for _ in 0..1 + r.below(3) {
        // Heads and counts stand in front.
        let at = if r.one_in(2) { r.below(words.min(24)) } else { r.below(words) } * 4;
        let from = r.below(words) * 4;
        let old = u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        let new = match r.below(5) {
            0 => old.wrapping_add(4),
            1 => old.wrapping_sub(1 + r.below(8) as u32),
            2 => u32::from_le_bytes(data[from..from + 4].try_into().unwrap()),
            3 => r.below(data.len() + 8) as u32,
            _ => r.edgy(32) as u32,
        };
        data[at..at + 4].copy_from_slice(&new.to_le_bytes());
    }
    if r.one_in(8) {
        data.truncate(r.below(data.len() + 1));
    }
}

impl Target for Blobs {
    fn name(&self) -> &'static str {
        "dxblob"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let mut parts = r.pick(&self.seeds).clone();
        for _ in 0..r.below(4) {
            let (i, other) = (r.below(parts.len()), r.pick(&self.seeds));
            match r.below(10) {
                0 if parts.len() > 1 => drop(parts.remove(i)),
                1 => parts.push(r.pick(other).clone()),
                2 => parts[i].1 = r.pick(other).1.clone(),
                3 => parts[i].1 = mutate(r, &parts[i].1, &other[0].1),
                _ => change(r, &mut parts[i].1),
            }
        }
        let bytes = write(&parts.iter().map(|(name, data)| Part { name: *name, data }).collect::<Vec<_>>());
        if r.one_in(16) { mutate(r, &bytes, &bytes) } else { bytes }
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let c = match Container::read(input) {
            Ok(c) => c,
            Err(e) => return vec![variant(&format!("{e:?}"))],
        };
        let mut seen = Vec::new();
        for flags in WAYS {
            let text = listing(input, flags, b"why");
            let all = region(input, flags, b"why", Region { from: 0, count: usize::MAX });
            assert_eq!(text.as_ref(), all.as_ref().ok().map(|a| &a.0), "a region of everything is another listing");
            seen.push(sig(&[flags.into(), text.map_or(0, |t| bucket(t.len()))]));
        }
        let from = input.first().map_or(0, |&b| usize::from(b)) + input.len() / 8;
        seen.push(region(input, 0x20, b"", Region { from, count: 5 }).map_or(1, |(_, end)| 2 + bucket(end)));
        for flags in 0..16 {
            let left = strip(&c, flags);
            assert!(Container::read(&left).is_ok_and(|l| l.sum_holds()), "no container is left");
        }
        for part in 0..32 {
            seen.push(sig(&[part.into(), get(&c, part).map_or(0, |p| bucket(p.len()))]));
            let _ = set(&c, part, &input[..input.len().min(40)]);
        }
        if let Some(r) = Reflection::read(&c) {
            seen.push(sig(&[7, bucket(r.buffers.len()), bucket(r.bindings.len()), bucket(r.inputs.len()), r.defined.into()]));
        }
        seen
    }

    fn max_input(&self) -> usize {
        64 << 10
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(64 << 20)
    }
}
