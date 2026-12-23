//! Whether a shader is valid.

use opos_gputypes::Error;
use opos_gputypes::shader::Shader;

pub fn check(shader: &Shader) -> Result<(), Error> {
    let _ = shader;
    Err(Error::Unsupported)
}
