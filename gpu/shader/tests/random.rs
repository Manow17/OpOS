//! Random shaders: they are valid, survive their own text and run.

use opos_shader::random::{Plan, World, shader};
use opos_shader::run::interpret;
use opos_shader::{Op, Shader, blocks, read, write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Calls `look` with each number below `many`, on up to eight threads.
fn each(many: u64, look: impl Fn(u64) + Sync) {
    let next = AtomicU64::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= many { break; }
                look(seed);
            });
        }
    });
}

/// `OPOS_SHADERS` of them; a million take 20 seconds on eight threads.
#[test]
fn many_run() {
    let many = std::env::var("OPOS_SHADERS").ok().and_then(|n| n.parse().ok()).unwrap_or(20_000);
    each(many, |seed| {
        let form = Arc::new(shader(seed, &Plan::any(seed)));
        let text = write(&form);
        let back = read(&text).unwrap_or_else(|e| panic!("seed {seed}: {e:?}\n{text}"));
        assert!(back == *form, "seed {seed}: another shader came back\n{text}");
        let mut world = World::new(seed, &form);
        let first = world.run(&*interpret(&form));
        assert_eq!(first, world.run(&*interpret(&Arc::new(back))), "seed {seed}\n{text}");
    });
}

/// Whether a Return is in `op`, at any depth.
fn returns(form: &Shader, op: &Op) -> bool {
    *op == Op::Return || blocks(op).any(|b| form.blocks[b.0 as usize].iter().any(|i| returns(form, &i.op)))
}

/// A slope looks at all four lanes of a quad: each must have come as far. So it
/// is in no block, and behind nothing that holds a Return.
#[test]
fn slopes_come_before_any_return() {
    let defined = |seed: u64| {
        let form = shader(seed, &Plan::any(seed));
        let (first, inside) = form.blocks.split_first().unwrap();
        let after = first.iter().skip_while(|i| !returns(&form, &i.op));
        !after.chain(inside.iter().flatten()).any(|i| matches!(i.op, Op::Slope { .. }))
    };
    assert!(defined(11798), "a Return two blocks deep");
    each(100_000, |seed| assert!(defined(seed), "seed {seed}"));
}

/// What the generator never writes is tested by nobody.
#[test]
fn every_operation_is_there() {
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..20_000 {
        let form = shader(seed, &Plan::any(seed));
        for line in write(&form).lines() {
            let line = line.split_once('=').map_or(line, |l| l.1);
            let words: Vec<_> = line.split_whitespace().collect();
            let known = |w: &&&str| w.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()) && !w.starts_with(|c: char| c.is_ascii_digit());
            for w in words.iter().filter(known) {
                if !(w.starts_with('v') && w[1..].parse::<u32>().is_ok()) { *seen.entry(w.to_string()).or_insert(0) += 1; }
            }
        }
    }
    println!("{seen:?}");
    let all = "neg abs not sqrt rsqrt rcp exp2 log2 sin cos fract floor ceil trunc round_even saturate count_bits first_low first_high first_high_signed reverse_bits \
        add sub mul mul_legacy mul_high mul_high_u div div_u rem_u rem min max min_u max_u and or xor shl shr shr_u mad fma bits_u bits eq ne lt le lt_u le_u select \
        float_to_int float_to_uint int_to_float uint_to_float widen widen_u narrow half_to_float float_to_half bool_to_int swap compare_swap \
        load store atomic shared scratch root4 sample gather fetch write atomic_texel counter up down size lod_of auto bias exact gradient compare offset \
        ballot read_lane lane_index lane_count samples targets least slopes input_of point_of input_at centroid vertex emit cut invocation_id domain_x \
        slope coarse fine discard lane_alive if else loop break continue return get set input output";
    let missing: Vec<_> = all.split_whitespace().filter(|w| !seen.contains_key(*w)).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

/// Half of what a shader makes should reach something; else it tests little.
#[test]
fn different_worlds_give_different_results() {
    let mut same = 0;
    for seed in 0..2_000 {
        let form = Arc::new(shader(seed, &Plan::any(seed)));
        let program = interpret(&form);
        same += u32::from(World::new(1, &form).run(&*program).outputs == World::new(2, &form).run(&*program).outputs && World::new(1, &form).run(&*program).memory == World::new(1, &form).first);
    }
    assert!(same < 100, "{same} of 2000 show nothing");
}

/// Text that someone broke gives an error, or a shader that is valid.
#[test]
fn mutated_text_never_panics() {
    let mut r = opos_shader::random::Random(9);
    let texts: Vec<_> = (0..64).map(|s| write(&shader(s, &Plan::any(s)))).collect();
    let words: Vec<_> = texts.iter().flat_map(|t| t.split_whitespace()).collect();
    let mut good = 0;
    for _ in 0..40_000 {
        let text = &texts[r.below(64) as usize];
        let mut parts: Vec<String> = text.split_inclusive(char::is_whitespace).map(String::from).collect();
        for _ in 0..1 + r.below(3) {
            if parts.is_empty() {
                break;
            }
            let i = r.below(parts.len() as u64) as usize;
            match r.below(6) {
                0 => drop(parts.remove(i)),
                1 => parts[i] = format!("{} ", words[r.below(words.len() as u64) as usize]),
                2 => { let j = r.below(parts.len() as u64) as usize; parts.swap(i, j) }
                3 => parts.truncate(i + 1),
                4 => parts[i] = format!("v{} ", r.next() as u32 >> r.below(32)),
                _ => { let c = char::from(32 + r.below(95) as u8); parts[i].insert(0, c) }
            }
        }
        if let Ok(s) = read(&parts.concat()) {
            good += 1;
            assert_eq!(read(&write(&s)), Ok(s));
        }
    }
    println!("{good} of 40000 still valid");
    assert!((1..30_000).contains(&good));
}
