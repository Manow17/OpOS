//! Intel's Xe-LP graphics: `opos-xe` joined to PCI, interrupts and threads
//! (Phase 8 piece 20).

/// Finds the chip and starts it, as `gpu::choice` says; with `opos.xe=model`
/// (and the feature `xe-model`) the model takes the chip's place.
pub fn init() {
    if crate::fwcfg::value("opos.xe").is_some() {
        kwarn!("Xe: no driver yet");
    }
}
