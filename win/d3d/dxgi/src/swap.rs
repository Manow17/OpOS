//! Swap chains as programs hold them.

use crate::answers::{hand, write};
use crate::asked::Asked;
use crate::com::Com;
use crate::device::{self, Source};
use crate::factory::Factory;
use crate::latency::{Pace, Waitable};
use crate::output::Output;
use crate::pictures::Pictures;
use crate::screen::Screen;
use crate::{Presents, hooks};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_ACCESSDENIED, E_INVALIDARG, E_NOINTERFACE, Guid, S_OK};
use opos_d3d_abi::d3d9::D3DCOLORVALUE;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::windows::RECT;
use opos_d3d_abi::{BOOL, Counts, Face, Held, Object};
use opos_d3d_common::{Lock, Private};

/// A window has one flip chain at a time.
struct Claim(usize);

static CLAIMED: Lock<Vec<usize>> = Lock::new(Vec::new());

impl Claim {
    fn new(window: usize) -> Result<Claim, i32> {
        let mut all = CLAIMED.lock();
        if all.contains(&window) {
            return Err(E_ACCESSDENIED);
        }
        all.push(window);
        Ok(Claim(window))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMED.lock().retain(|&window| window != self.0);
    }
}

pub struct SwapChain {
    face: Face<IDXGISwapChain4::Table>,
    counts: Counts,
    private: Private,
    /// Taken before `pictures`, where both are.
    about: Lock<About>,
    pictures: Lock<Pictures>,
    screen: Arc<Screen>,
    _claim: Option<Claim>,
    /// What the pictures are drawn with goes after them.
    device: Com,
    queue: bool,
    factory: Held<Factory>,
}

/// What programs set and get.
struct About {
    asked: Asked,
    background: D3DCOLORVALUE,
    rotation: DXGI_MODE_ROTATION,
    /// The part of the buffers that is shown.
    source: [u32; 2],
}

impl SwapChain {
    pub(crate) fn make(factory: Held<Factory>, with: Source, asked: Asked) -> Result<Held<SwapChain>, i32> {
        let Source { draws, settings, device, queue } = with;
        let asked = asked.check(queue, draws.gpu().formats())?;
        let claim = asked.flips().then(|| Claim::new(asked.window)).transpose()?;
        let pace = if asked.waitable() { Pace::Own(Waitable::new()?) } else { Pace::Device(settings) };
        let pictures = Pictures::new(draws, pace, asked.window, &asked.chain()?)?;
        let about = About { asked, background: D3DCOLORVALUE::default(), rotation: DXGI_MODE_ROTATION_IDENTITY, source: [asked.desc.Width, asked.desc.Height] };
        let screen = Arc::new(Screen::new(asked.window));
        hooks::watch(&screen, factory.windows());
        let made = Held::new(|this| SwapChain {
            face: Face::new(&IDXGISwapChain4::Of::<SwapChain>::TABLE, this),
            counts: Counts::new(),
            private: Private::new(),
            about: Lock::new(about),
            pictures: Lock::new(pictures),
            screen,
            _claim: claim,
            device,
            queue,
            factory,
        });
        if !asked.full.Windowed.is() {
            made.screen.enter(0);
        }
        Ok(made)
    }

    fn flips(&self) -> bool {
        self.about.lock().asked.flips()
    }

    /// As it is now, full screen or not.
    fn asked(&self) -> Asked {
        let mut asked = self.about.lock().asked;
        asked.full.Windowed = self.screen.monitor().is_none().into();
        asked
    }

    fn present(&self, interval: u32, flags: u32, damage: &[[i32; 4]]) -> i32 {
        let asked = self.about.lock().asked;
        if interval > 4 || !flags_fit(&asked, interval, flags) {
            return DXGI_ERROR_INVALID_CALL;
        }
        let covered = self.screen.covered();
        let mut pictures = self.pictures.lock();
        if let Err(why) = pictures.ramp(self.screen.ramp()) {
            return why;
        }
        match pictures.present(interval, flags, damage) {
            S_OK if covered => DXGI_STATUS_OCCLUDED,
            answer => answer,
        }
    }

    /// ResizeBuffers and its younger brother; `with`: another queue.
    fn resize(&self, count: u32, size: [u32; 2], format: DXGI_FORMAT, flags: u32, with: Option<Source>) -> i32 {
        let mut about = self.about.lock();
        let mut pictures = self.pictures.lock();
        let new = match about.asked.resized(count, size, format, flags, pictures.held()) {
            Ok(new) => new,
            Err(why) => return why,
        };
        let desc = match new.chain() {
            Ok(desc) => desc,
            Err(why) => return why,
        };
        let answer = match with {
            Some(source) => pictures.resize_with(source.draws, &desc),
            None => pictures.resize(&desc),
        };
        if answer == S_OK {
            about.asked = new;
            about.source = [new.desc.Width, new.desc.Height];
        }
        answer
    }

    /// The device's adapter, where the device says it.
    fn output(&self) -> Option<Held<Output>> {
        let device = self.device.pointer();
        // SAFETY: the device lives; what answers IDXGIDevice has its table.
        let adapter = unsafe {
            Com::ask(device, &IDXGIDevice::IIDS[0]).ok().and_then(|device| {
                let mut adapter = core::ptr::null_mut();
                ((**device.pointer().cast::<*const IDXGIDevice::Table>()).GetAdapter)(device.pointer(), &mut adapter);
                let adapter = Com::owned(adapter)?;
                device::adapter(adapter.pointer())
            })
        };
        if adapter.is_some_and(|a| !a.has_screen()) {
            return None;
        }
        let window = self.about.lock().asked.window;
        self.factory.output_of(window)
    }
}

/// Which bits of Present's flags go with a chain, as measured: a flip takes
/// few of them together, the older kinds ignore what they do not know.
fn flags_fit(asked: &Asked, interval: u32, flags: u32) -> bool {
    const OLDER_NEVER: u32 = DXGI_PRESENT_STEREO_PREFER_RIGHT | DXGI_PRESENT_STEREO_TEMPORARY_MONO | DXGI_PRESENT_RESTRICT_TO_OUTPUT | DXGI_PRESENT_ALLOW_TEARING;
    const FLIP: u32 = DXGI_PRESENT_DO_NOT_SEQUENCE | DXGI_PRESENT_RESTART | DXGI_PRESENT_DO_NOT_WAIT | DXGI_PRESENT_USE_DURATION | DXGI_PRESENT_ALLOW_TEARING;
    if !asked.flips() {
        return flags & OLDER_NEVER == 0;
    }
    let tears = flags & DXGI_PRESENT_ALLOW_TEARING == 0 || asked.tears() && interval == 0;
    flags == DXGI_PRESENT_TEST || flags & !FLIP == 0 && tears
}

impl Object for SwapChain {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face.answers(iid, IDXGISwapChain4::IIDS)
    }
}

impl Drop for SwapChain {
    fn drop(&mut self) {
        hooks::forget(&self.screen);
        self.screen.leave();
    }
}

dxgi_object!(SwapChain, this => Some(&this.factory));

impl IDXGIDeviceSubObject::Methods for SwapChain {
    unsafe fn GetDevice(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.device.give(iid, out) }
    }
}

impl IDXGISwapChain::Methods for SwapChain {
    unsafe fn Present(&self, interval: u32, flags: u32) -> i32 {
        self.present(interval, flags, &[])
    }

    unsafe fn GetBuffer(&self, at: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers, or null.
        let Some(out) = (unsafe { out.as_mut() }) else { return DXGI_ERROR_INVALID_CALL };
        *out = core::ptr::null_mut();
        // SAFETY: as above.
        let Some(iid) = (unsafe { iid.as_ref() }) else { return E_INVALIDARG };
        let mut pictures = self.pictures.lock();
        match pictures.buffer(at).map(|buffer| buffer.query(iid)) {
            Ok(Some(face)) => *out = face,
            Ok(None) => return E_NOINTERFACE,
            Err(why) => return why,
        }
        S_OK
    }

    unsafe fn SetFullscreenState(&self, full: BOOL, target: *mut c_void) -> i32 {
        if !full.is() {
            if !target.is_null() {
                return DXGI_ERROR_INVALID_CALL;
            }
            self.screen.leave();
            return S_OK;
        }
        let mut about = DXGI_OUTPUT_DESC::default();
        // SAFETY: the program's output or null; what answers has the table.
        if let Ok(output) = unsafe { Com::ask(target, &IDXGIOutput::IIDS[0]) } {
            // SAFETY: as above.
            unsafe { ((**output.pointer().cast::<*const IDXGIOutput::Table>()).GetDesc)(output.pointer(), &mut about) };
        }
        self.screen.enter(about.Monitor);
        S_OK
    }

    unsafe fn GetFullscreenState(&self, full: *mut BOOL, target: *mut *mut c_void) -> i32 {
        let monitor = self.screen.monitor();
        // SAFETY: the program's pointers, or null: it need not ask for both.
        unsafe {
            write(full, monitor.is_some().into(), S_OK);
            if !target.is_null() {
                // The one it fills, whether its adapter has outputs or not.
                let output = monitor.and_then(|monitor| self.factory.output_on(monitor));
                hand(output.as_ref(), &IDXGIOutput::IIDS[0], target, S_OK);
            }
        }
        S_OK
    }

    unsafe fn GetDesc(&self, desc: *mut DXGI_SWAP_CHAIN_DESC) -> i32 {
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, self.asked().describe(), E_INVALIDARG) }
    }

    unsafe fn ResizeBuffers(&self, count: u32, width: u32, height: u32, format: DXGI_FORMAT, flags: u32) -> i32 {
        self.resize(count, [width, height], format, flags, None)
    }

    unsafe fn ResizeTarget(&self, mode: *const DXGI_MODE_DESC) -> i32 {
        // SAFETY: the program's structure, or null.
        let Some(mode) = (unsafe { mode.as_ref() }) else { return DXGI_ERROR_INVALID_CALL };
        self.screen.resize(mode.Width, mode.Height);
        S_OK
    }

    unsafe fn GetContainingOutput(&self, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's pointer.
        unsafe { hand(self.output().as_ref(), &IDXGIOutput::IIDS[0], out, DXGI_ERROR_UNSUPPORTED) }
    }

    /// Only of flips and full screens, once a picture was seen.
    unsafe fn GetFrameStatistics(&self, out: *mut DXGI_FRAME_STATISTICS) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        if !self.flips() && self.screen.monitor().is_none() {
            return DXGI_ERROR_UNSUPPORTED;
        }
        match self.pictures.lock().statistics() {
            // SAFETY: the program's structure.
            Some(now) => unsafe { write(out, now, DXGI_ERROR_INVALID_CALL) },
            None => DXGI_ERROR_FRAME_STATISTICS_DISJOINT,
        }
    }

    unsafe fn GetLastPresentCount(&self, out: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { write(out, self.pictures.lock().count(), DXGI_ERROR_INVALID_CALL) }
    }
}

impl IDXGISwapChain1::Methods for SwapChain {
    unsafe fn GetDesc1(&self, desc: *mut DXGI_SWAP_CHAIN_DESC1) -> i32 {
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, self.asked().desc, E_INVALIDARG) }
    }

    unsafe fn GetFullscreenDesc(&self, desc: *mut DXGI_SWAP_CHAIN_FULLSCREEN_DESC) -> i32 {
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, self.asked().full, E_INVALIDARG) }
    }

    unsafe fn GetHwnd(&self, out: *mut usize) -> i32 {
        // SAFETY: the program's place, or null.
        unsafe { write(out, self.screen.window, DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn GetCoreWindow(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if !out.is_null() {
            // SAFETY: the program's pointers.
            unsafe { hand(None::<&Held<SwapChain>>, iid, out, DXGI_ERROR_INVALID_CALL) };
        }
        DXGI_ERROR_INVALID_CALL
    }

    unsafe fn Present1(&self, interval: u32, flags: u32, how: *const DXGI_PRESENT_PARAMETERS) -> i32 {
        // SAFETY: the program's structure, or null, which Windows does not survive.
        let Some(how) = (unsafe { how.as_ref() }) else { return DXGI_ERROR_INVALID_CALL };
        let asked = self.about.lock().asked;
        let bounds = [asked.desc.Width as i32, asked.desc.Height as i32];
        let inside = |r: &[i32; 4]| r[0] >= 0 && r[1] >= 0 && r[0] < r[2] && r[1] < r[3] && r[2] <= bounds[0] && r[3] <= bounds[1];
        let sides = |r: &RECT| [r.left, r.top, r.right, r.bottom];
        // SAFETY: as many rectangles as the program says; a rectangle and a
        // point, or null.
        let (changed, moved, by) = unsafe {
            let changed: Vec<[i32; 4]> = if how.pDirtyRects.is_null() { Vec::new() } else { core::slice::from_raw_parts(how.pDirtyRects, how.DirtyRectsCount as usize).iter().map(sides).collect() };
            (changed, how.pScrollRect.as_ref().map(sides), how.pScrollOffset.as_ref().map_or([0; 2], |by| [by.x, by.y]))
        };
        if how.DirtyRectsCount != 0 || moved.is_some() {
            // Only a chain whose buffers go round in order says what is new,
            // and only with a new picture.
            let keeps = matches!(asked.desc.SwapEffect, DXGI_SWAP_EFFECT_SEQUENTIAL | DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL);
            let new = flags & (DXGI_PRESENT_TEST | DXGI_PRESENT_DO_NOT_SEQUENCE) == 0;
            let right = keeps && new && changed.len() == how.DirtyRectsCount as usize && changed.iter().all(inside) && self.pictures.lock().presented();
            // The rectangle is where it goes to, not where it comes from.
            let from = |r: [i32; 4]| [r[0].saturating_sub(by[0]), r[1].saturating_sub(by[1]), r[2].saturating_sub(by[0]), r[3].saturating_sub(by[1])];
            let moves = moved.is_none_or(|r| asked.flips() && inside(&r) && inside(&from(r)));
            if !(right && moves) {
                return DXGI_ERROR_INVALID_CALL;
            }
        }
        self.present(interval, flags, if moved.is_some() { &[] } else { &changed })
    }

    unsafe fn IsTemporaryMonoSupported(&self) -> BOOL {
        BOOL::FALSE
    }

    unsafe fn GetRestrictToOutput(&self, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's place, or null.
        unsafe { write(out, core::ptr::null_mut(), DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn SetBackgroundColor(&self, color: *const D3DCOLORVALUE) -> i32 {
        // SAFETY: the program's colour, or null.
        let Some(color) = (unsafe { color.as_ref() }).filter(|c| [c.r, c.g, c.b, c.a].iter().all(|&n| n <= 1.0)) else { return DXGI_ERROR_INVALID_CALL };
        self.about.lock().background = *color;
        S_OK
    }

    unsafe fn GetBackgroundColor(&self, out: *mut D3DCOLORVALUE) -> i32 {
        // SAFETY: the program's colour, or null.
        unsafe { write(out, self.about.lock().background, DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn SetRotation(&self, rotation: DXGI_MODE_ROTATION) -> i32 {
        let mut about = self.about.lock();
        if !about.asked.flips() || !(DXGI_MODE_ROTATION_IDENTITY..=DXGI_MODE_ROTATION_ROTATE270).contains(&rotation) {
            return DXGI_ERROR_INVALID_CALL;
        }
        about.rotation = rotation;
        S_OK
    }

    unsafe fn GetRotation(&self, out: *mut DXGI_MODE_ROTATION) -> i32 {
        let about = self.about.lock();
        if !about.asked.flips() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's number, or null.
        unsafe { write(out, about.rotation, DXGI_ERROR_INVALID_CALL) }
    }
}

impl IDXGISwapChain2::Methods for SwapChain {
    unsafe fn SetSourceSize(&self, width: u32, height: u32) -> i32 {
        let mut about = self.about.lock();
        let most = about.asked.desc;
        if !about.asked.flips() || width > most.Width || height > most.Height {
            return DXGI_ERROR_INVALID_CALL;
        }
        about.source = [width, height];
        S_OK
    }

    unsafe fn GetSourceSize(&self, width: *mut u32, height: *mut u32) -> i32 {
        if width.is_null() || height.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        let source = self.about.lock().source;
        // SAFETY: the program's numbers.
        unsafe { (width.write(source[0]), height.write(source[1])) };
        S_OK
    }

    unsafe fn SetMaximumFrameLatency(&self, most: u32) -> i32 {
        self.pictures.lock().pace().waitable().map_or(DXGI_ERROR_INVALID_CALL, |waitable| waitable.set(most))
    }

    unsafe fn GetMaximumFrameLatency(&self, out: *mut u32) -> i32 {
        let pictures = self.pictures.lock();
        if pictures.pace().waitable().is_none() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's number, or null.
        unsafe { write(out, pictures.pace().most(), DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn GetFrameLatencyWaitableObject(&self) -> usize {
        self.pictures.lock().pace().waitable().map_or(0, Waitable::handle)
    }

    /// For chains of compositions only.
    unsafe fn SetMatrixTransform(&self, _matrix: *const DXGI_MATRIX_3X2_F) -> i32 {
        DXGI_ERROR_INVALID_CALL
    }

    unsafe fn GetMatrixTransform(&self, _matrix: *mut DXGI_MATRIX_3X2_F) -> i32 {
        DXGI_ERROR_INVALID_CALL
    }
}

/// The screen is sRGB, and so are the pictures.
const SRGB: DXGI_COLOR_SPACE_TYPE = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;

impl IDXGISwapChain3::Methods for SwapChain {
    unsafe fn GetCurrentBackBufferIndex(&self) -> u32 {
        self.pictures.lock().index()
    }

    unsafe fn CheckColorSpaceSupport(&self, space: DXGI_COLOR_SPACE_TYPE, out: *mut u32) -> i32 {
        const PRESENT: u32 = DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT;
        // SAFETY: the program's number, or null.
        unsafe { write(out, if space == SRGB { PRESENT } else { 0 }, E_INVALIDARG) }
    }

    unsafe fn SetColorSpace1(&self, space: DXGI_COLOR_SPACE_TYPE) -> i32 {
        if space == SRGB { S_OK } else { E_INVALIDARG }
    }

    unsafe fn ResizeBuffers1(&self, count: u32, width: u32, height: u32, format: DXGI_FORMAT, flags: u32, nodes: *const u32, queues: *const *mut c_void) -> i32 {
        if !self.queue || nodes.is_null() || queues.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: there is a queue for each buffer; one GPU, so all are alike.
        match unsafe { device::source(queues.read()) } {
            Ok(with) => self.resize(count, [width, height], format, flags, Some(with)),
            Err(why) => why,
        }
    }
}

impl IDXGISwapChain4::Methods for SwapChain {
    /// Taken and not used: the screen has no more light than usual.
    unsafe fn SetHDRMetaData(&self, kind: DXGI_HDR_METADATA_TYPE, size: u32, _data: *mut c_void) -> i32 {
        const HDR10: u32 = 28; // DXGI_HDR_METADATA_HDR10's bytes
        if (kind, size) == (DXGI_HDR_METADATA_TYPE_HDR10, HDR10) { S_OK } else { E_INVALIDARG }
    }
}
