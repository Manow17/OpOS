//! A shader as text, for tests and dumps.

use alloc::string::String;
use opos_gputypes::Error;
use opos_gputypes::shader::Shader;

pub fn write(shader: &Shader) -> String {
    let _ = shader;
    unimplemented!("Phase 8 piece 5")
}

pub fn read(text: &str) -> Result<Shader, Error> {
    let _ = text;
    Err(Error::Unsupported)
}
