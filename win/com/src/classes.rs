//! OpOS's own classes.

use crate::{Guid, guid};

/// OpOS's own classes and the system DLL each is in; ole32 looks here after
/// the registry.
pub const CLASSES: &[(Guid, &str)] = &[
    (guid("BCDE0395-E52F-467C-8E3D-C4579291692E"), "mmdevapi.dll"),  // MMDeviceEnumerator
    (guid("47D4D946-62E8-11CF-93BC-444553540000"), "dsound.dll"),    // DirectSound
    (guid("3901CC3F-84B5-4FA4-BA35-AA8172B8A09B"), "dsound.dll"),    // DirectSound8
    (guid("25E609E4-B259-11CF-BFC7-444553540000"), "dinput8.dll"),   // DirectInput8
    (guid("25E609E5-B259-11CF-BFC7-444553540000"), "dinput8.dll"),   // DirectInputDevice8
    (guid("5A508685-A254-4FBA-9B82-9A24B00306AF"), "xaudio2_7.dll"), // XAudio2 2.7
    (guid("CAC1105F-619B-4D04-831A-44E1CBF12D57"), "xaudio2_7.dll"), // AudioVolumeMeter 2.7
    (guid("6A93130E-1D53-41D1-A9CF-E758800BB179"), "xaudio2_7.dll"), // AudioReverb 2.7
];
