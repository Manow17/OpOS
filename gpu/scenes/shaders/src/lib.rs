//! `opos-scene-shaders`: every shader of the test scenes, by name.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use opos_shader::Shader;

pub fn all() -> Vec<(&'static str, Shader)> {
    Vec::new() // piece 11
}
