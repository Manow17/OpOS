//! CreateSoundBuffer and DuplicateSoundBuffer as a program calls them, with
//! a device that has no stream: nothing plays, and no other thread takes the
//! state.

use super::*;
use crate::engine::Device;
use core::ptr::null_mut;

/// `Sound::new` itself checks that the state is free.
#[test]
fn sounds_are_built_without_the_lock() {
    // 16-bit PCM in two channels, 44,100 Hz.
    let format = [0x0002_0001u32, 44_100, 176_400, 0x0010_0004, 0];
    let flags = DSBCAPS_GLOBALFOCUS | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRL3D | DSBCAPS_CTRLFREQUENCY;
    let mut description = [24, flags, 4000, 0, 0, 0];
    // SAFETY: the description's last 8 bytes are its pointer to the format;
    // the calls get what COM's rules ask for, and each reference is given
    // back once.
    unsafe {
        description.as_mut_ptr().add(4).cast::<*const u32>().write_unaligned(format.as_ptr());
        STATE.hold().devices.insert(1, Device::new());
        let device = (*Object::new(Kind::Device { eight: true }, 1, 0)).take();
        let (mut first, mut second) = (null_mut(), null_mut());
        assert_eq!(create(device, description.as_ptr(), &mut first, null_mut()), Ok(S_OK));
        let key = |buffer| object::of(buffer).key.load(Relaxed);
        {
            let mut state = STATE.hold();
            let sound = state.sound(key(first)).unwrap();
            (sound.volume, sound.pan, sound.frequency) = (-600, 300, 22_050);
        }
        assert_eq!(duplicate_sound_buffer(device, first, &mut second), S_OK);
        {
            let mut state = STATE.hold();
            let memory = state.sound(key(first)).unwrap().memory.clone();
            let sound = state.sound(key(second)).unwrap();
            assert_eq!((sound.device, sound.volume, sound.pan, sound.frequency), (1, -600, 300, 22_050));
            assert!(sound.place.is_some() && alloc::sync::Arc::ptr_eq(&memory, &sound.memory));
        }
        for reference in [first, second, device] {
            assert_eq!((IUNKNOWN.release)(reference), 0);
        }
        let state = STATE.hold();
        assert!(state.sounds.is_empty() && state.devices.is_empty());
    }
}
