//! What several tests need.

use opos_shader::random::HELP;
use opos_shader::run::Call;

/// A call of a shader that looks at nothing: all lanes run.
pub fn empty_call() -> Call {
    let none = core::ptr::null_mut::<u8>();
    Call { live: 0xff, helpers: 0, killed: 0, reserved: 0, inputs: none.cast(), outputs: none.cast(), system: none.cast(), root: none.cast(), views: none, samplers: none, shared: none, scratch: none, ..Call::new(&HELP) }
}
