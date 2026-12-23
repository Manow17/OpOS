//! What stands behind a DirectInput device: the system keyboard, the
//! system mouse (`worker.rs`) or a controller (`pads.rs`).

use crate::device::Shared;
use crate::worker::Which;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_com::Guid;
use opos_dinput::object::Object;

/// What DIDEVICEINSTANCE says of a device.
#[derive(Clone)]
pub struct Instance {
    pub instance: Guid,
    pub product: Guid,
    pub dev_type: u32,
    pub instance_name: String,
    pub product_name: String,
    pub ff_driver: Guid,
    pub usage_page: u16,
    pub usage: u16,
}

/// The part of DIDEVCAPS that is not counted from the objects.
#[derive(Clone, Copy, Default)]
pub struct Caps {
    /// DIDC_* without DIDC_ATTACHED.
    pub flags: u32,
    pub ff_sample_period: u32,
    pub ff_min_time: u32,
    pub firmware: u32,
    pub hardware: u32,
    pub ff_driver: u32,
}

/// The two motors of a controller. `effect.rs` computes their strength.
pub trait Motors: Send + Sync {
    fn rumble(&self, low: u16, high: u16);
}

pub trait Source: Send + Sync {
    fn instance(&self) -> &Instance;
    fn caps(&self) -> Caps;
    /// In EnumObjects's order.
    fn objects(&self) -> &[Object];
    fn attached(&self) -> bool;
    /// The system's keyboard or mouse; None: a controller.
    fn system(&self) -> Option<Which> {
        None
    }
    /// Begins to call `device.feed` or `change` with what happens, until
    /// `release`. Called with the device's lock not held; `watch` says
    /// whether the program needs changes as they come (buffered data, an
    /// event). Gives the values now, or None for `held` to be asked.
    fn acquire(&self, device: &Arc<Shared>, watch: bool) -> Result<Option<Vec<i32>>, i32>;
    fn release(&self, device: &Arc<Shared>);
    /// A value for each object now, and the tick count (ms) it dates from,
    /// for devices that are asked; None for those that `feed`. An
    /// error is DIERR_INPUTLOST: the device is gone.
    fn read(&self) -> Option<Result<(u32, Vec<i32>), i32>> {
        None
    }
    /// What is pressed as the device is acquired. Called with the device's
    /// lock held, so it takes none that is held while `feed` is called.
    fn held(&self) -> Vec<i32> {
        vec![0; self.objects().len()]
    }
    /// VID and PID (DIPROP_VIDPID), the path (DIPROP_GUIDANDPATH) and the
    /// number (DIPROP_JOYSTICKID) of a controller.
    fn hid(&self) -> Option<Hid> {
        None
    }
    fn motors(&self) -> Option<Arc<dyn Motors>> {
        None
    }
}

pub struct Hid {
    pub vendor: u16,
    pub product: u16,
    pub path: String,
    pub number: u32,
}
