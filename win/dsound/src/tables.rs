//! DirectSound's interfaces as `dsound.h` lays them out: their tables.

use crate::space::{self, Vector};
use core::ffi::c_void;
use opos_com::{Guid, Unknown};

macro_rules! table {
    ($(#[$doc:meta])* $name:ident { $($method:ident($($arg:ty),*);)* }) => {
        $(#[$doc])*
        #[repr(C)]
        pub struct $name {
            pub unknown: Unknown,
            $(pub $method: unsafe extern "system" fn(*mut c_void, $($arg),*) -> i32,)*
        }
    };
}

table! {
    /// IDirectSound8; IDirectSound is the same without the last method.
    DirectSound {
        create_sound_buffer(*const u32, *mut *mut c_void, *mut c_void);
        get_caps(*mut u32);
        duplicate_sound_buffer(*mut c_void, *mut *mut c_void);
        set_cooperative_level(usize, u32);
        compact();
        get_speaker_config(*mut u32);
        set_speaker_config(u32);
        initialize(*const Guid);
        verify_certification(*mut u32);
    }
}

table! {
    /// IDirectSoundBuffer8; IDirectSoundBuffer ends with `restore`.
    SoundBuffer {
        get_caps(*mut u32);
        get_current_position(*mut u32, *mut u32);
        get_format(*mut u8, u32, *mut u32);
        get_volume(*mut i32);
        get_pan(*mut i32);
        get_frequency(*mut u32);
        get_status(*mut u32);
        initialize(*mut c_void, *const u32);
        lock(u32, u32, *mut *mut u8, *mut u32, *mut *mut u8, *mut u32, u32);
        play(u32, u32, u32);
        set_current_position(u32);
        set_format(*const u8);
        set_volume(i32);
        set_pan(i32);
        set_frequency(u32);
        stop();
        unlock(*mut u8, u32, *mut u8, u32);
        restore();
        set_fx(u32, *const c_void, *mut u32);
        acquire_resources(u32, u32, *mut u32);
        get_object_in_path(*const Guid, u32, *const Guid, *mut *mut c_void);
    }
}

table! {
    /// IDirectSoundNotify.
    Notify {
        set_notification_positions(u32, *const Notification);
    }
}

table! {
    /// IDirectSound3DBuffer.
    Buffer3d {
        get_all_parameters(*mut space::Buffer);
        get_cone_angles(*mut u32, *mut u32);
        get_cone_orientation(*mut Vector);
        get_cone_outside_volume(*mut i32);
        get_max_distance(*mut f32);
        get_min_distance(*mut f32);
        get_mode(*mut u32);
        get_position(*mut Vector);
        get_velocity(*mut Vector);
        set_all_parameters(*const space::Buffer, u32);
        set_cone_angles(u32, u32, u32);
        set_cone_orientation(f32, f32, f32, u32);
        set_cone_outside_volume(i32, u32);
        set_max_distance(f32, u32);
        set_min_distance(f32, u32);
        set_mode(u32, u32);
        set_position(f32, f32, f32, u32);
        set_velocity(f32, f32, f32, u32);
    }
}

table! {
    /// IDirectSound3DListener.
    Listener3d {
        get_all_parameters(*mut space::Listener);
        get_distance_factor(*mut f32);
        get_doppler_factor(*mut f32);
        get_orientation(*mut Vector, *mut Vector);
        get_position(*mut Vector);
        get_rolloff_factor(*mut f32);
        get_velocity(*mut Vector);
        set_all_parameters(*const space::Listener, u32);
        set_distance_factor(f32, u32);
        set_doppler_factor(f32, u32);
        set_orientation(f32, f32, f32, f32, f32, f32, u32);
        set_position(f32, f32, f32, u32);
        set_rolloff_factor(f32, u32);
        set_velocity(f32, f32, f32, u32);
        commit_deferred_settings();
    }
}

table! {
    /// IKsPropertySet.
    PropertySet {
        get(*const Guid, u32, *const c_void, u32, *mut c_void, u32, *mut u32);
        set(*const Guid, u32, *const c_void, u32, *const c_void, u32);
        query_support(*const Guid, u32, *mut u32);
    }
}

table! {
    /// IDirectSoundCapture.
    Capture {
        create_capture_buffer(*const u32, *mut *mut c_void, *mut c_void);
        get_caps(*mut u32);
        initialize(*const Guid);
    }
}

table! {
    /// IDirectSoundFullDuplex.
    FullDuplex {
        initialize(*const Guid, *const Guid, *const u32, *const u32, usize, u32, *mut *mut c_void, *mut *mut c_void);
    }
}

/// DSBPOSITIONNOTIFY.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Notification {
    pub offset: u32,
    pub event: usize,
}
