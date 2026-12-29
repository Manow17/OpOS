//! Outputs: the monitors user32 knows.

use crate::adapter::Adapter;
use crate::answers::write;
use crate::colors::POINTS;
use crate::modes::{self, Modes};
use crate::screen::Screen;
use crate::sys::{self, Monitor, Rect};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, Guid, S_OK};
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::windows::RECT;
use opos_d3d_abi::{BOOL, Counts, Face, Held, Object};
use opos_d3d_common::{Lock, Private};

const PRIMARY: u32 = 1;

/// user32's monitors, the primary one first.
pub fn monitors() -> Vec<usize> {
    unsafe extern "system" fn found(monitor: usize, _: usize, _: *const Rect, all: isize) -> i32 {
        // SAFETY: the vector below, which nobody else has now.
        unsafe { (*(all as *mut Vec<usize>)).push(monitor) };
        1
    }
    let mut all = Vec::new();
    // SAFETY: `found` gets the vector it expects.
    unsafe { sys::EnumDisplayMonitors(0, 0, found, (&raw mut all) as isize) };
    all.sort_by_key(|&m| about(m).is_none_or(|a| a.flags & PRIMARY == 0));
    all
}

/// None: the monitor is gone.
pub fn about(monitor: usize) -> Option<Monitor> {
    let mut about = Monitor { size: size_of::<Monitor>() as u32, whole: [0; 4], work: [0; 4], flags: 0, device: [0; 32] };
    // SAFETY: a structure of the size it says.
    (unsafe { sys::GetMonitorInfoW(monitor, &mut about) } != 0).then_some(about)
}

pub struct Output {
    face: Face<IDXGIOutput6::Table>,
    counts: Counts,
    private: Private,
    adapter: Held<Adapter>,
    monitor: usize,
    device: [u16; 32],
    /// Asked for once: a program walks through them format by format.
    modes: Lock<Option<Modes>>,
}

impl Output {
    pub(crate) fn new(adapter: Held<Adapter>, monitor: usize) -> Held<Output> {
        Held::new(|this| Output {
            face: Face::new(&IDXGIOutput6::Of::<Output>::TABLE, this),
            counts: Counts::new(),
            private: Private::new(),
            adapter,
            monitor,
            device: about(monitor).map_or([0; 32], |a| a.device),
            modes: Lock::new(None),
        })
    }

    fn modes<T>(&self, ask: impl FnOnce(&Modes) -> T) -> T {
        ask(self.modes.lock().get_or_insert_with(|| Modes::of(&self.device)))
    }

    fn describe(&self) -> DXGI_OUTPUT_DESC1 {
        let place = about(self.monitor).map_or([0; 4], |a| a.whole);
        DXGI_OUTPUT_DESC1 {
            DeviceName: self.device,
            DesktopCoordinates: RECT { left: place[0], top: place[1], right: place[2], bottom: place[3] },
            AttachedToDesktop: BOOL::TRUE,
            Rotation: DXGI_MODE_ROTATION_IDENTITY,
            Monitor: self.monitor,
            BitsPerColor: 8,
            ColorSpace: DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            // sRGB's, and an ordinary screen's light.
            RedPrimary: [0.64, 0.33],
            GreenPrimary: [0.3, 0.6],
            BluePrimary: [0.15, 0.06],
            WhitePoint: [0.3127, 0.329],
            MinLuminance: 0.5,
            MaxLuminance: 270.0,
            MaxFullFrameLuminance: 270.0,
        }
    }

    /// Writes a list the way DXGI does: only how many without a place for it.
    ///
    /// # Safety
    /// `count` is null or a number, `out` null or room for so many.
    unsafe fn list<T>(&self, format: DXGI_FORMAT, flags: u32, count: *mut u32, out: *mut T, turn: fn(&DXGI_MODE_DESC1) -> T) -> i32 {
        // SAFETY: the caller's word.
        let Some(count) = (unsafe { count.as_mut() }) else { return DXGI_ERROR_INVALID_CALL };
        let all = self.modes(|m| m.list(format, flags));
        let room = core::mem::replace(count, all.len() as u32);
        if out.is_null() {
            return S_OK;
        }
        *count = room.min(all.len() as u32);
        for (i, mode) in all.iter().take(room as usize).enumerate() {
            // SAFETY: the caller's word.
            unsafe { out.add(i).write(turn(mode)) };
        }
        if (room as usize) < all.len() { DXGI_ERROR_MORE_DATA } else { S_OK }
    }
}

impl Object for Output {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face.answers(iid, IDXGIOutput6::IIDS)
    }
}

dxgi_object!(Output, this => Some(&this.adapter));

impl IDXGIOutput::Methods for Output {
    unsafe fn GetDesc(&self, desc: *mut DXGI_OUTPUT_DESC) -> i32 {
        let DXGI_OUTPUT_DESC1 { DeviceName, DesktopCoordinates, AttachedToDesktop, Rotation, Monitor, .. } = self.describe();
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, DXGI_OUTPUT_DESC { DeviceName, DesktopCoordinates, AttachedToDesktop, Rotation, Monitor }, E_INVALIDARG) }
    }

    unsafe fn GetDisplayModeList(&self, format: DXGI_FORMAT, flags: u32, count: *mut u32, out: *mut DXGI_MODE_DESC) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.list(format, flags, count, out, modes::older) }
    }

    unsafe fn FindClosestMatchingMode(&self, like: *const DXGI_MODE_DESC, out: *mut DXGI_MODE_DESC, device: *mut c_void) -> i32 {
        // SAFETY: the program's pointers, or null.
        let (Some(like), Some(out)) = (unsafe { like.as_ref() }, unsafe { out.as_mut() }) else { return DXGI_ERROR_INVALID_CALL };
        match self.modes(|m| m.closest(&modes::newer(like), !device.is_null())) {
            Ok(found) => *out = modes::older(&found),
            Err(why) => return why,
        }
        S_OK
    }

    unsafe fn WaitForVBlank(&self) -> i32 {
        sys::DwmFlush();
        S_OK
    }

    /// Nobody owns the screen: full screen is a window over it.
    unsafe fn TakeOwnership(&self, _device: *mut c_void, _exclusive: BOOL) -> i32 {
        S_OK
    }

    unsafe fn ReleaseOwnership(&self) {}

    /// Gamma is a full screen's, and gone with it.
    unsafe fn GetGammaControlCapabilities(&self, out: *mut DXGI_GAMMA_CONTROL_CAPABILITIES) -> i32 {
        if Screen::on(self.monitor).is_none() {
            return DXGI_ERROR_INVALID_CALL;
        }
        let steps = core::array::from_fn(|n| n as f32 / (POINTS - 1) as f32);
        let all = DXGI_GAMMA_CONTROL_CAPABILITIES { ScaleAndOffsetSupported: BOOL::FALSE, MaxConvertedValue: 1.0, MinConvertedValue: 0.0, NumGammaControlPoints: POINTS as u32, ControlPointPositions: steps };
        // SAFETY: the program's structure, or null.
        unsafe { write(out, all, DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn SetGammaControl(&self, ramp: *const DXGI_GAMMA_CONTROL) -> i32 {
        // SAFETY: as above.
        let (Some(screen), Some(ramp)) = (Screen::on(self.monitor), unsafe { ramp.as_ref() }) else { return DXGI_ERROR_INVALID_CALL };
        screen.set_ramp(Arc::new(ramp.GammaCurve));
        S_OK
    }

    unsafe fn GetGammaControl(&self, out: *mut DXGI_GAMMA_CONTROL) -> i32 {
        let Some(screen) = Screen::on(self.monitor) else { return DXGI_ERROR_INVALID_CALL };
        let grey = |v: f32| DXGI_RGB { Red: v, Green: v, Blue: v };
        let curve = screen.ramp().map_or_else(|| core::array::from_fn(|n| grey(n as f32 / (POINTS - 1) as f32)), |ramp| *ramp);
        // SAFETY: as above.
        unsafe { write(out, DXGI_GAMMA_CONTROL { Scale: grey(1.0), Offset: grey(0.0), GammaCurve: curve }, DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn SetDisplaySurface(&self, surface: *mut c_void) -> i32 {
        if surface.is_null() { S_OK } else { DXGI_ERROR_INVALID_CALL }
    }

    unsafe fn GetDisplaySurfaceData(&self, _to: *mut c_void) -> i32 {
        DXGI_ERROR_INVALID_CALL
    }

    unsafe fn GetFrameStatistics(&self, _out: *mut DXGI_FRAME_STATISTICS) -> i32 {
        DXGI_ERROR_INVALID_CALL
    }
}

impl IDXGIOutput1::Methods for Output {
    unsafe fn GetDisplayModeList1(&self, format: DXGI_FORMAT, flags: u32, count: *mut u32, out: *mut DXGI_MODE_DESC1) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.list(format, flags, count, out, |m| *m) }
    }

    unsafe fn FindClosestMatchingMode1(&self, like: *const DXGI_MODE_DESC1, out: *mut DXGI_MODE_DESC1, device: *mut c_void) -> i32 {
        // SAFETY: the program's pointers, or null.
        let (Some(like), Some(out)) = (unsafe { like.as_ref() }, unsafe { out.as_mut() }) else { return DXGI_ERROR_INVALID_CALL };
        match self.modes(|m| m.closest(like, !device.is_null())) {
            Ok(found) => *out = found,
            Err(why) => return why,
        }
        S_OK
    }

    unsafe fn GetDisplaySurfaceData1(&self, _to: *mut c_void) -> i32 {
        DXGI_ERROR_INVALID_CALL
    }

    /// Programs that record the screen use the desktop's own picture instead.
    unsafe fn DuplicateOutput(&self, _device: *mut c_void, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer, or null.
        unsafe { crate::answers::hand(None::<&Held<Output>>, &IDXGIOutput::IIDS[0], out, DXGI_ERROR_UNSUPPORTED) }
    }
}

impl IDXGIOutput2::Methods for Output {
    unsafe fn SupportsOverlays(&self) -> BOOL {
        BOOL::FALSE
    }
}

impl IDXGIOutput3::Methods for Output {
    unsafe fn CheckOverlaySupport(&self, _format: DXGI_FORMAT, device: *mut c_void, flags: *mut u32) -> i32 {
        if device.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the program's number, or null.
        unsafe { write(flags, 0, E_INVALIDARG) }
    }
}

impl IDXGIOutput4::Methods for Output {
    unsafe fn CheckOverlayColorSpaceSupport(&self, _format: DXGI_FORMAT, _space: DXGI_COLOR_SPACE_TYPE, device: *mut c_void, flags: *mut u32) -> i32 {
        if device.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the program's number, or null.
        unsafe { write(flags, 0, E_INVALIDARG) }
    }
}

impl IDXGIOutput5::Methods for Output {
    unsafe fn DuplicateOutput1(&self, device: *mut c_void, _flags: u32, _count: u32, _formats: *const DXGI_FORMAT, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { IDXGIOutput1::Methods::DuplicateOutput(self, device, out) }
    }
}

impl IDXGIOutput6::Methods for Output {
    unsafe fn GetDesc1(&self, desc: *mut DXGI_OUTPUT_DESC1) -> i32 {
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, self.describe(), E_INVALIDARG) }
    }

    unsafe fn CheckHardwareCompositionSupport(&self, flags: *mut u32) -> i32 {
        const BOTH: u32 = DXGI_HARDWARE_COMPOSITION_SUPPORT_FLAG_FULLSCREEN | DXGI_HARDWARE_COMPOSITION_SUPPORT_FLAG_WINDOWED;
        // SAFETY: the program's number, or null.
        unsafe { write(flags, BOTH, E_INVALIDARG) }
    }
}
