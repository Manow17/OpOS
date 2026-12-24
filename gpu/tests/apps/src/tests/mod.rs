//! What the scenes draw on the software GPU, against plain Rust.

mod cubes;
mod endless;
mod frame;
mod particles;

use crate::native::Rig;

#[test]
fn a_program_has_a_scene_by_its_name() {
    let rig = Rig::default();
    for name in ["cubes", "particles", "gpuresize"] {
        rig.draw(&mut *crate::scene(name, &rig.device).unwrap(), &rig.target(64, 48), 1);
    }
    assert!(crate::scene("other", &rig.device).is_err());
}
