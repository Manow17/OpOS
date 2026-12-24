//! The decoder against `packets.txt`, which was worked out from the same
//! pages by another reader who never saw the decoder.

use opos_xe_model::decode::{self, state};
use opos_xe_model::{Breach, Packet};
use std::collections::BTreeMap;

struct Example {
    line: usize,
    state: bool,
    name: String,
    compute: bool,
    fields: BTreeMap<String, Vec<u64>>,
    words: Vec<u32>,
}

/// Fields of zero are left out: the file names them in groups only. A
/// repeated field has one name in the decoder where the manual counts them
/// ("Data DWord 0"), the manual writes both "Dword" and "DWord", and names a
/// colour once for each of its formats.
fn note(fields: &mut BTreeMap<String, Vec<u64>>, name: &str, value: u64) {
    const COUNTED: [&str; 4] = ["Data DWord ", "Operand1 Data Dword ", "Operand2 Data Dword ", "Extended Parameter "];
    if value != 0 {
        let name = COUNTED.iter().find(|c| name.starts_with(**c)).map_or(name, |c| c.trim_end());
        let name = [" As S31", " As FLOAT32", " As UNORM8"].iter().fold(name, |n, end| n.strip_suffix(end).unwrap_or(n));
        fields.entry(name.replace("DWord", "Dword")).or_default().push(value);
    }
}

fn examples() -> Vec<Example> {
    let mut out: Vec<Example> = Vec::new();
    for (i, line) in include_str!("../packets.txt").lines().enumerate() {
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "packet" | "state" => out.push(Example {
                line: i + 1,
                state: key == "state",
                name: rest.trim_start_matches("SW Generated ").into(),
                compute: false,
                fields: BTreeMap::new(),
                words: Vec::new(),
            }),
            "field" => {
                let (name, value) = rest.split_once(" = 0x").expect("a field has a value");
                let fields = &mut out.last_mut().unwrap().fields;
                if name == "Fill Color" {
                    // Four words, the lowest first.
                    let color = u128::from_str_radix(value, 16).unwrap();
                    (0..4).for_each(|i| note(fields, name, (color >> (32 * i)) as u32 as u64));
                } else {
                    note(fields, name, u64::from_str_radix(value, 16).unwrap());
                }
            }
            "words" => out.last_mut().unwrap().words.extend(rest.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap())),
            "note" => out.last_mut().unwrap().compute |= rest.contains("compute engine"),
            "from" | "" => {}
            _ if key.starts_with('#') => {}
            _ => panic!("line {}: {line}", i + 1),
        }
    }
    out
}

/// A structure by its name; the blend state is a word and eight entries.
fn structure(name: &str, words: &[u32]) -> Result<Packet, Breach> {
    let shape = state::find(name).unwrap_or_else(|| panic!("{name} is not known"));
    let mut packet = shape.read(0, words)?;
    if name == "BLEND_STATE" {
        for entry in words[1..].chunks(2) {
            let entry = state::BLEND_ENTRY.read(0, entry)?;
            packet.fields.extend(entry.fields);
            packet.words.extend(entry.words);
        }
    }
    Ok(packet)
}

#[test]
fn every_example_is_read_as_the_manual_says() {
    let mut wrong = Vec::new();
    let mut examples = examples();
    // Four are not read by this decoder. SO_DECL_ENTRY: a part of
    // 3DSTATE_SO_DECL_LIST, which is read whole. Two surfaces of video: their
    // planes lie over fields that the decoder names as other surfaces do. A
    // border colour of 8 bits: only the sampler's surface tells it from one
    // of 32 bits.
    let video = |e: &Example| e.fields.contains_key("X Offset for U or UV Plane") || e.fields.contains_key("Y Offset for U or UV Plane");
    examples.retain(|e| e.name != "SO_DECL_ENTRY" && !video(e) && !e.fields.contains_key("Border Color Red As U8"));
    assert!(examples.len() > 280, "the file has {} examples", examples.len());
    for e in &examples {
        let engine = match e.name.as_str() {
            n if n.starts_with("XY_") || n == "MI_FLUSH_DW" => decode::COPY,
            _ if e.compute => decode::COMPUTE,
            _ => decode::RENDER,
        };
        let packet = if e.state {
            structure(&e.name, &e.words)
        } else {
            decode::command(engine, 0, &e.words)
        };
        match packet {
            Err(breach) => wrong.push(format!("line {}: {}: {breach:x?}", e.line, e.name)),
            Ok(p) => {
                let mut fields = BTreeMap::new();
                p.fields.iter().for_each(|f| note(&mut fields, f.0, f.1));
                if p.name != e.name || p.words != e.words || fields != e.fields {
                    let differ = |a: &BTreeMap<String, Vec<u64>>, b: &BTreeMap<String, Vec<u64>>| {
                        a.iter().filter(|x| b.get(x.0) != Some(x.1)).map(|x| format!("{:x?}", x)).collect::<Vec<_>>().join(", ")
                    };
                    wrong.push(format!("line {}: {}\n   file:  {}\n   model: {}", e.line, e.name, differ(&e.fields, &fields), differ(&fields, &e.fields)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), examples.len(), wrong.join("\n"));
}
