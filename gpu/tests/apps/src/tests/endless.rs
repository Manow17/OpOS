use crate::native::Rig;

/// (It is not run: nothing would end it but this process's end.)
#[test]
fn it_can_be_submitted() {
    crate::endless(&Rig::default().device).unwrap();
}
