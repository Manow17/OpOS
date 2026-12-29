//! What programs ask of a swap chain, and which wishes Windows refuses with
//! what: all of it measured on Windows 11 with WARP, in this order.

use crate::sys;
use crate::{ChainDesc, Model};
use opos_com::{E_ACCESSDENIED, E_INVALIDARG};
use opos_d3d_abi::BOOL;
use opos_d3d_abi::dxgi::*;
use opos_d3d_common::Formats;

const MOST_BUFFERS: u32 = 16;
/// The layer's largest texture. (WARP takes any size.)
const LARGEST: u32 = 16384;

const FLIP_FORMATS: [u32; 4] = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM];
const OLDER_FORMATS: [u32; 7] = [
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R10G10B10A2_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_B8G8R8A8_UNORM,
    WIDE,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
];
/// Ten bits a channel, which reach below 0 and above 1.
const WIDE: u32 = DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM;
const BGRA: [u32; 2] = [DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB];
const FLIP_USAGE: u32 = DXGI_USAGE_SHADER_INPUT | DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_BACK_BUFFER | DXGI_USAGE_UNORDERED_ACCESS;

const WAITABLE: u32 = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
const TEARING: u32 = DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
/// Bit 13 has no name in the headers; Windows takes it.
const KNOWN_FLAGS: u32 = DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH
    | DXGI_SWAP_CHAIN_FLAG_GDI_COMPATIBLE
    | DXGI_SWAP_CHAIN_FLAG_RESTRICTED_CONTENT
    | DXGI_SWAP_CHAIN_FLAG_RESTRICT_SHARED_RESOURCE_DRIVER
    | DXGI_SWAP_CHAIN_FLAG_DISPLAY_ONLY
    | WAITABLE
    | TEARING
    | DXGI_SWAP_CHAIN_FLAG_RESTRICTED_TO_ALL_HOLOGRAPHIC_DISPLAYS
    | 0x2000;

/// A chain as the program described it, with its size filled in.
#[derive(Clone, Copy)]
pub struct Asked {
    pub window: usize,
    pub desc: DXGI_SWAP_CHAIN_DESC1,
    pub full: DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
}

impl Asked {
    /// CreateSwapChain's.
    pub fn older(d: &DXGI_SWAP_CHAIN_DESC) -> Asked {
        Asked {
            window: d.OutputWindow,
            desc: DXGI_SWAP_CHAIN_DESC1 {
                Width: d.BufferDesc.Width,
                Height: d.BufferDesc.Height,
                Format: d.BufferDesc.Format,
                SampleDesc: d.SampleDesc,
                BufferUsage: d.BufferUsage,
                BufferCount: d.BufferCount,
                SwapEffect: d.SwapEffect,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: d.Flags,
                ..Default::default()
            },
            full: DXGI_SWAP_CHAIN_FULLSCREEN_DESC { RefreshRate: d.BufferDesc.RefreshRate, ScanlineOrdering: d.BufferDesc.ScanlineOrdering, Scaling: d.BufferDesc.Scaling, Windowed: d.Windowed },
        }
    }

    /// CreateSwapChainForHwnd's.
    pub fn newer(window: usize, desc: &DXGI_SWAP_CHAIN_DESC1, full: Option<&DXGI_SWAP_CHAIN_FULLSCREEN_DESC>) -> Asked {
        let windowed = DXGI_SWAP_CHAIN_FULLSCREEN_DESC { RefreshRate: DXGI_RATIONAL { Numerator: 0, Denominator: 1 }, Windowed: BOOL::TRUE, ..Default::default() };
        Asked { window, desc: *desc, full: full.copied().unwrap_or(windowed) }
    }

    pub fn flips(&self) -> bool {
        self.model().is_some_and(Model::flips)
    }

    pub fn waitable(&self) -> bool {
        self.desc.Flags & WAITABLE != 0
    }

    pub fn tears(&self) -> bool {
        self.desc.Flags & TEARING != 0
    }

    fn model(&self) -> Option<Model> {
        Some(match self.desc.SwapEffect {
            DXGI_SWAP_EFFECT_DISCARD => Model::Discard,
            DXGI_SWAP_EFFECT_SEQUENTIAL => Model::Sequential,
            DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL => Model::FlipSequential,
            DXGI_SWAP_EFFECT_FLIP_DISCARD => Model::FlipDiscard,
            _ => return None,
        })
    }

    /// Whether a chain may be made of it, but for the window's other chains.
    /// `queue`: for Direct3D 12.
    pub fn check(self, queue: bool, formats: &Formats) -> Result<Asked, i32> {
        let d = &self.desc;
        let model = self.model().filter(|m| m.flips() || !queue).ok_or(DXGI_ERROR_INVALID_CALL)?;
        let flips = model.flips();
        let one = d.SampleDesc.Count == 1 && d.SampleDesc.Quality == 0;
        let right = (1 + u32::from(flips)..=MOST_BUFFERS).contains(&d.BufferCount)
            && d.Flags & !KNOWN_FLAGS == 0
            && matches!(d.AlphaMode, DXGI_ALPHA_MODE_UNSPECIFIED | DXGI_ALPHA_MODE_IGNORE)
            && !d.Stereo.is();
        let of_kind = if flips {
            FLIP_FORMATS.contains(&d.Format) && one && d.BufferUsage & !FLIP_USAGE == 0 && d.Scaling <= DXGI_SCALING_NONE
        } else {
            d.Flags & (WAITABLE | TEARING) == 0 && d.Scaling == DXGI_SCALING_STRETCH
        };
        if !(right && of_kind) {
            return Err(DXGI_ERROR_INVALID_CALL);
        }
        let samples = d.SampleDesc.Quality == 0 && (one || d.Format != WIDE && formats.samples(d.Format, d.SampleDesc.Count));
        if !flips && !(OLDER_FORMATS.contains(&d.Format) && samples) || !flags_fit(d.Flags, d.Format, flips) {
            return Err(E_INVALIDARG);
        }
        if sys::thread_of(self.window).is_none() {
            return Err(E_ACCESSDENIED); // another program's, the desktop, none
        }
        self.fill()
    }

    /// ResizeBuffers: what the chain is afterwards. `held`: the program still
    /// has a buffer or a view of one.
    pub fn resized(&self, count: u32, size: [u32; 2], format: u32, flags: u32, held: bool) -> Result<Asked, i32> {
        const NEVER: u32 = DXGI_SWAP_CHAIN_FLAG_NONPREROTATED | DXGI_SWAP_CHAIN_FLAG_FULLSCREEN_VIDEO;
        let mut new = *self;
        let flips = self.flips();
        if count > MOST_BUFFERS {
            return Err(E_INVALIDARG);
        }
        if flags & NEVER != 0 || held && !flips {
            return Err(DXGI_ERROR_INVALID_CALL);
        }
        if count != 0 {
            new.desc.BufferCount = count;
        }
        if format != DXGI_FORMAT_UNKNOWN {
            new.desc.Format = format;
        }
        [new.desc.Width, new.desc.Height] = size;
        new.desc.Flags = flags;
        let known: &[u32] = if flips { &FLIP_FORMATS } else { &OLDER_FORMATS };
        // Whether it waits or tears is settled when it is made.
        let same = (flags ^ self.desc.Flags) & (WAITABLE | TEARING) == 0;
        if !known.contains(&new.desc.Format) || flips && new.desc.BufferCount == 1 || flags & !KNOWN_FLAGS != 0 || !same || !flags_fit(flags, new.desc.Format, flips) {
            return Err(E_INVALIDARG);
        }
        if held {
            return Err(DXGI_ERROR_INVALID_CALL);
        }
        if sys::IsWindow(self.window) == 0 {
            if size.contains(&0) {
                return Err(DXGI_ERROR_INVALID_CALL);
            }
            if flips {
                return Err(E_ACCESSDENIED);
            }
        }
        new.fill()
    }

    /// No width or no height: both are the client area's, or 8 without one.
    fn fill(mut self) -> Result<Asked, i32> {
        let d = &mut self.desc;
        if d.Width == 0 || d.Height == 0 {
            [d.Width, d.Height] = sys::client(self.window);
        }
        if d.Width == 0 || d.Height == 0 {
            [d.Width, d.Height] = [8, 8];
        }
        if d.Width.max(d.Height) > LARGEST { Err(E_INVALIDARG) } else { Ok(self) }
    }

    /// Of one that was checked.
    pub fn chain(&self) -> Result<ChainDesc, i32> {
        let d = &self.desc;
        let made = if d.Format == WIDE { DXGI_FORMAT_R10G10B10A2_UNORM } else { d.Format };
        let (Some(format), Some(model)) = (opos_d3d_common::format(made), self.model()) else { return Err(E_INVALIDARG) };
        Ok(ChainDesc { width: d.Width, height: d.Height, format, number: d.Format, buffers: d.BufferCount, samples: d.SampleDesc.Count, usage: d.BufferUsage, flags: d.Flags, model })
    }

    /// GetDesc's structure.
    pub fn describe(&self) -> DXGI_SWAP_CHAIN_DESC {
        let (d, f) = (&self.desc, &self.full);
        DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC { Width: d.Width, Height: d.Height, RefreshRate: f.RefreshRate, Format: d.Format, ScanlineOrdering: f.ScanlineOrdering, Scaling: f.Scaling },
            SampleDesc: d.SampleDesc,
            BufferUsage: d.BufferUsage,
            BufferCount: d.BufferCount,
            OutputWindow: self.window,
            Windowed: f.Windowed,
            SwapEffect: d.SwapEffect,
            Flags: d.Flags,
        }
    }
}

/// GDI draws into BGRA only, and flips share with every driver.
fn flags_fit(flags: u32, format: u32, flips: bool) -> bool {
    (flags & DXGI_SWAP_CHAIN_FLAG_GDI_COMPATIBLE == 0 || BGRA.contains(&format)) && !(flips && flags & DXGI_SWAP_CHAIN_FLAG_RESTRICT_SHARED_RESOURCE_DRIVER != 0)
}
