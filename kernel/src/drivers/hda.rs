//! Intel High Definition Audio controllers (PCI class 04/03), from the High
//! Definition Audio Specification 1.0a; what the codecs say is read by
//! `opos-hda`. Phase 7 piece 4 writes the driver, a [`crate::audio::Card`].

/// Finds the controllers, starts them and registers their cards with
/// `audio`. Returns how many there are.
pub fn init() -> usize {
    0
}
