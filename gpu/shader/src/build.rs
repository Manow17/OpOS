//! Writing a shader.

use opos_gputypes::Error;
use opos_gputypes::shader::*;

/// Writes a shader; blocks are closures. Types are checked as it goes.
pub struct Builder(());
impl Builder {
    pub fn new(stage: Stage) -> Builder {
        let _ = stage;
        unimplemented!("Phase 8 piece 5")
    }
    pub fn input(&mut self, slot: u32, component: u32, kind: Interpolate) -> Value {
        let _ = (slot, component, kind);
        unimplemented!("Phase 8 piece 5")
    }
    pub fn output(&mut self, slot: u32, component: u32, system: Option<Sys>, value: Value) {
        let _ = (slot, component, system, value);
        unimplemented!("Phase 8 piece 5")
    }
    pub fn f32(&mut self, v: f32) -> Value {
        let _ = v;
        unimplemented!("Phase 8 piece 5")
    }
    pub fn i32(&mut self, v: i32) -> Value {
        let _ = v;
        unimplemented!("Phase 8 piece 5")
    }
    pub fn var(&mut self, t: Type) -> Var {
        let _ = t;
        unimplemented!("Phase 8 piece 5")
    }
    /// The first `count` count.
    pub fn op(&mut self, count: u8, op: Op) -> [Value; 4] {
        let _ = (count, op);
        unimplemented!("Phase 8 piece 5")
    }
    pub fn when(&mut self, on: Value, then: &mut dyn FnMut(&mut Builder), other: Option<&mut dyn FnMut(&mut Builder)>) {
        let _ = (on, then, other);
        unimplemented!("Phase 8 piece 5")
    }
    pub fn repeat(&mut self, body: &mut dyn FnMut(&mut Builder)) {
        let _ = body;
        unimplemented!("Phase 8 piece 5")
    }
    pub fn finish(self) -> Result<Shader, Error> {
        Err(Error::Unsupported)
    }
}
