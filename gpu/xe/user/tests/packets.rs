//! Every command and state against the examples piece 19 worked out from
//! Intel's manual (`gpu/xe/model/packets.txt`): two readings of it have to
//! give the same bits.

use opos_xe_user::forms::{COMMANDS, STATES, blend_state_entry, vertex_buffer_state, vertex_element_state};
use opos_xe_user::words::{Field, Form, set};
use std::collections::{BTreeMap, BTreeSet};

/// Commands and states with a part that repeats: from which word on, how many
/// words apart, and the part.
const REPEATED: [(&str, u8, u8, Option<&Form>); 4] = [
    ("3DSTATE_VERTEX_BUFFERS", 1, 4, Some(&vertex_buffer_state::FORM)),
    ("3DSTATE_VERTEX_ELEMENTS", 1, 2, Some(&vertex_element_state::FORM)),
    ("BLEND_STATE", 1, 2, Some(&blend_state_entry::FORM)),
    ("MI_LOAD_REGISTER_IMM", 0, 2, None),
];

/// Commands of more than one length; the form has the one used here.
const LENGTHS: [&str; 2] = ["MI_STORE_DATA_IMM", "3DPRIMITIVE"];

/// Fields the examples never set: read from the manual once only.
const UNSEEN: [(&str, &str); 1] = [("3DSTATE_SAMPLE_PATTERN", "4x Sample3 X Offset")];

#[derive(Default)]
struct Example {
    name: String,
    fields: Vec<(String, u128)>,
    words: Vec<u32>,
}

fn examples(text: &str) -> Vec<Example> {
    let mut all = Vec::<Example>::new();
    for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "packet" | "state" => all.push(Example { name: rest.into(), ..Example::default() }),
            "field" => {
                let (name, value) = rest.rsplit_once(" = 0x").expect("a field has a value");
                let value = u128::from_str_radix(value, 16).expect("hex");
                all.last_mut().expect("in an example").fields.push((name.into(), value));
            }
            "words" => {
                let words = rest.split_whitespace().map(|w| u32::from_str_radix(w, 16).expect("hex"));
                all.last_mut().expect("in an example").words.extend(words);
            }
            _ => {}
        }
    }
    all
}

/// The bits a field covers.
fn cover(words: &mut [u32], field: Field) {
    let every = if field.width == 64 { u64::MAX } else { (1 << field.width) - 1 };
    set(words, Field { address: false, ..field }, every);
}

#[test]
fn the_forms_give_the_manuals_words() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../model/packets.txt");
    let examples = examples(&std::fs::read_to_string(path).expect("piece 19's packets"));
    let forms: BTreeMap<&str, &Form> = COMMANDS.iter().chain(STATES).map(|f| (f.name, *f)).collect();
    let mut wrong = Vec::new();
    let mut seen = BTreeSet::new();
    let mut compared = 0;
    for example in &examples {
        let Some(form) = forms.get(example.name.as_str()) else { continue };
        let repeated = REPEATED.iter().find(|r| r.0 == example.name);
        let length = example.words.len();
        let mut words = vec![0; length];
        let mut known = vec![0; length];
        let mut times = BTreeMap::<&str, u8>::new();
        let mut rest = Vec::new();
        let has = |name: &str| form.fields.iter().any(|f| f.0 == name && f.1.bit + f.1.width > 32);
        for (name, value) in &example.fields {
            // The upper half of an address that is one field here.
            if name.strip_suffix(" High").is_some_and(has) {
                continue;
            }
            let high = example.fields.iter().find(|f| f.0 == format!("{name} High") && has(name));
            let value = value | high.map_or(0, |f| f.1 << 32);
            let time = times.entry(name).or_default();
            let part = repeated.and_then(|r| Some((r, r.3?)));
            let field = |form: &Form| form.fields.iter().find(|f| f.0 == name).map(|f| f.1);
            let (whose, base, field) = match (field(form), part) {
                (Some(f), _) => (*form, 0, f),
                (None, Some((r, part))) if field(part).is_some() => (part, r.1, field(part).expect("just seen")),
                _ => {
                    rest.push(name);
                    continue;
                }
            };
            let field = Field { word: field.word + base + *time * repeated.map_or(0, |r| r.2), ..field };
            *time += 1;
            if value != 0 {
                seen.insert((whose.name, name.as_str()));
            }
            set(&mut words, field, u64::try_from(value).expect("a field of up to 64 bits"));
            cover(&mut known, field);
        }
        // The opcode, and the length of a command that has one.
        words[0] |= form.head;
        known[0] |= if LENGTHS.contains(&form.name) { form.head & !0xFF } else { form.head };
        let whole = rest.iter().all(|n| *n == "DWord Length");
        if whole {
            known.fill(!0);
            if repeated.is_some() && form.head != 0 || LENGTHS.contains(&form.name) {
                words[0] = words[0] & !0xFF | (length as u32 - 2);
            }
        }
        if repeated.is_none() && !LENGTHS.contains(&form.name) && length != usize::from(form.words) {
            wrong.push(format!("{}: {length} words, not {}", example.name, form.words));
        }
        for i in 0..length {
            if words[i] & known[i] != example.words[i] & known[i] {
                wrong.push(format!("{} word {i}: {:08x}, the manual {:08x} (of {:08x})", example.name, words[i], example.words[i], known[i]));
            }
        }
        compared += 1;
    }
    let unseen: BTreeSet<_> = forms.values().flat_map(|f| f.fields.iter().map(|x| (f.name, x.0))).filter(|f| !seen.contains(f)).collect();
    println!("{compared} of {} examples compared, {} fields", examples.len(), seen.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(unseen, UNSEEN.into_iter().collect(), "fields without an example");
}
