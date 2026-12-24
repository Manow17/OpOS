//! How much the passes save. A constant is no instruction here: compilers put
//! it into those that use it.

mod common;

use common::length;
use opos_shader::Shader;
use opos_shader_passes::optimize;

/// Says how many instructions `shaders` lose, and returns before and after.
fn saved(what: &str, shaders: &[(String, Shader)]) -> [usize; 2] {
    let mut sum = [0; 2];
    for (name, s) in shaders {
        let mut after = s.clone();
        optimize(&mut after);
        let count = [length(s), length(&after)];
        assert!(count[1] <= count[0], "{name} is longer");
        println!("{name:24} {:4} -> {:4}", count[0], count[1]);
        (0..2).for_each(|k| sum[k] += count[k]);
    }
    println!("OPOS-METRIC passes_saved_{what} {:.1} % ({} of {} instructions in {} shaders)", 100.0 * (sum[0] - sum[1]) as f64 / sum[0] as f64, sum[0] - sum[1], sum[0], shaders.len());
    sum
}

#[test]
fn on_the_scenes_shaders() {
    let all: Vec<_> = opos_scene_shaders::all().into_iter().map(|(n, s)| (n.to_string(), s)).collect();
    let [before, after] = saved("scenes", &all);
    assert!(after < before);
}
