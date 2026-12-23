//! `opos-scene-shaders`: every shader of the test scenes, by name. The
//! compilers' tests use them too. `gpu/scenes/windows/*.hlsl` has each once
//! more in Microsoft's language, for the references.

#![no_std]

extern crate alloc;

pub mod arith;
mod code;
mod compute;
mod pixel;
mod texture;
mod vertex;

use alloc::vec::Vec;
use code::Code;
use opos_shader::{Builder, Shader, Stage};

type Entry = (&'static str, Stage, fn(&mut Code));

fn entries() -> impl Iterator<Item = &'static Entry> {
    [vertex::ALL, pixel::ALL, texture::ALL, arith::ALL, compute::ALL].into_iter().flatten()
}

fn write(&(name, stage, write): &Entry) -> Shader {
    let mut c = Code(Builder::new(stage));
    write(&mut c);
    c.0.finish().unwrap_or_else(|e| panic!("the shader {name}: {e:?}"))
}

/// Every shader; the names begin with `v_`, `p_` or `c_` for the stage.
pub fn all() -> Vec<(&'static str, Shader)> {
    entries().map(|e| (e.0, write(e))).collect()
}

/// The shader called `name`.
pub fn shader(name: &str) -> Option<Shader> {
    entries().find(|e| e.0 == name).map(write)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_are_valid_and_differ() {
        let all = all();
        for (i, (name, s)) in all.iter().enumerate() {
            let stage = match s.stage {
                Stage::Vertex => "v_",
                Stage::Pixel => "p_",
                _ => "c_",
            };
            assert!(name.starts_with(stage), "{name}");
            opos_shader::check(s).unwrap();
            // A recorded scene finds the name by the shader.
            assert!(all[..i].iter().all(|(n, t)| n != name && t != s), "{name} is there twice");
            assert_eq!(opos_shader::read(&opos_shader::write(s)).as_ref(), Ok(s), "{name} as text");
        }
        assert_eq!(shader("p_tex"), all.iter().find(|a| a.0 == "p_tex").map(|a| a.1.clone()));
    }
}
