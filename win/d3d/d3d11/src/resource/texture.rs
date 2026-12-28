//! Textures of one, two and three dimensions.

use super::{Linear, Priority, check, contents, dxgi_resource};
use crate::child::{Child, Class, child, counted, put, same};
use crate::device::Device;
use crate::memory::{Picture, Place};
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, Guid, S_FALSE};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{Face, Held, Object, S_OK};
use opos_d3d_common::{Lock, Shape, format, shape, stored};
use opos_gputypes::{Dimension, TextureDesc, usage};

/// What the three kinds of description say, in one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Desc {
    /// D1, D2 or D3.
    pub dimension: Dimension,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub layers: u32,
    pub mips: u32,
    /// DXGI's number, typeless or not.
    pub format: u32,
    pub samples: u32,
    pub quality: u32,
    pub usage: D3D11_USAGE,
    pub bind: u32,
    pub cpu: u32,
    pub misc: u32,
    pub layout: D3D11_TEXTURE_LAYOUT,
}

impl Desc {
    /// Of a mip: width, height, depth.
    pub fn size(&self, mip: u32) -> [u32; 3] {
        [self.width, self.height, self.depth].map(|s| s.checked_shr(mip).unwrap_or(0).max(1))
    }

    pub fn subresources(&self) -> u32 {
        self.mips * self.layers
    }

    /// The same for the layer, of a checked one.
    fn picture(&self) -> TextureDesc {
        const USES: [(u32, u32); 3] = [(D3D11_BIND_RENDER_TARGET, usage::TARGET), (D3D11_BIND_DEPTH_STENCIL, usage::DEPTH), (D3D11_BIND_UNORDERED_ACCESS, usage::STORAGE)];
        let own = format(self.format);
        let depth = self.bind & D3D11_BIND_DEPTH_STENCIL != 0 || own.is_some() && stored(self.format, true) == own;
        let format = stored(self.format, depth).expect("the checks know the format, and that it can be depth");
        // The runtime's own blits sample every texture, whatever the program does.
        let usage = USES.iter().filter(|(bind, _)| self.bind & bind != 0).fold(usage::SAMPLED, |all, (_, one)| all | one);
        TextureDesc { dimension: self.dimension, format, width: self.width, height: self.height, depth: self.depth, layers: self.layers, mips: self.mips, samples: self.samples, usage }
    }
}

pub struct Texture {
    pub child: Child,
    // Its face as a texture is the one of its dimension.
    one: Face<ID3D11Texture1D::Table>,
    two: Face<ID3D11Texture2D1::Table>,
    three: Face<ID3D11Texture3D1::Table>,
    dxgi: Face<IDXGIResource1::Table>,
    surface: Face<IDXGISurface2::Table>,
    pub desc: Desc,
    pub shape: Shape,
    /// A swap chain's buffer, to be drawn to in every format of its family.
    pub recast: bool,
    /// Of a staging texture: how its subresources lie in `Now::place`.
    pub linear: Option<Linear>,
    priority: Priority,
    now: Lock<Now>,
}

/// What a texture is at the moment.
#[derive(Clone)]
pub struct Now {
    pub serial: u64,
    /// None for a staging texture.
    pub picture: Option<Picture>,
    /// A staging texture's bytes.
    pub place: Option<Place>,
}

static ONE: ID3D11Texture1D::Table = ID3D11Texture1D::Of::<Texture>::TABLE;
static TWO: ID3D11Texture2D1::Table = ID3D11Texture2D1::Of::<Texture>::TABLE;
static THREE: ID3D11Texture3D1::Table = ID3D11Texture3D1::Of::<Texture>::TABLE;
static DXGI: IDXGIResource1::Table = IDXGIResource1::Of::<Texture>::TABLE;
static SURFACE: IDXGISurface2::Table = IDXGISurface2::Of::<Texture>::TABLE;

impl Texture {
    /// Of a description that was checked.
    pub fn new(device: &Device, desc: &Desc, shape: Shape, linear: Option<Linear>, picture: Option<Picture>, place: Option<Place>) -> Held<Texture> {
        Texture::of(device, desc, shape, linear, Now { serial: 0, picture, place }, false)
    }

    /// A swap chain's buffer. Its picture has the format that the program's is
    /// made in: DXGI's 89 has none of its own.
    pub fn presented(device: &Device, desc: &Desc, picture: Picture) -> Option<Held<Texture>> {
        let made = picture.texture.desc.format as u32;
        let recast = device.gpu.formats().support11(made)[0] & D3D11_FORMAT_SUPPORT_BACK_BUFFER_CAST != 0;
        let shape = shape(made)?;
        Some(Texture::of(device, desc, shape, None, Now { serial: 0, picture: Some(picture), place: None }, recast))
    }

    fn of(device: &Device, desc: &Desc, shape: Shape, linear: Option<Linear>, now: Now, recast: bool) -> Held<Texture> {
        Held::new(|at| Texture {
            child: Child::new(device),
            one: Face::new(&ONE, at),
            two: Face::new(&TWO, at),
            three: Face::new(&THREE, at),
            dxgi: Face::new(&DXGI, at),
            surface: Face::new(&SURFACE, at),
            desc: *desc,
            shape,
            recast,
            linear,
            priority: Priority::new(),
            now: Lock::new(now),
        })
    }

    /// Checks the description and makes what it says. `only`: the program wants
    /// to know, but no texture.
    ///
    /// # Safety
    /// `data` is null or has all subresources, each as large as it must be.
    pub unsafe fn create(device: &Device, desc: Desc, data: *const D3D11_SUBRESOURCE_DATA, only: bool) -> Result<Held<Texture>, i32> {
        let (desc, shape) = check::texture(device, desc, !data.is_null()).ok_or(E_INVALIDARG)?;
        // SAFETY: the caller's word.
        let data = unsafe { contents::given(data, desc.subresources()) }?;
        if !data.as_ref().is_none_or(|data| contents::apart(&desc, &shape, data)) {
            return Err(E_INVALIDARG);
        }
        if only {
            return Err(S_FALSE);
        }
        let failed = |e| device.error(e);
        if desc.usage == D3D11_USAGE_STAGING {
            let linear = Linear::new(&desc, &shape);
            let place = device.memory.buffer(linear.size, true).map_err(failed)?;
            if let Some(data) = data {
                // SAFETY: the caller's word.
                unsafe { contents::lay(&place, &desc, &linear, &data) };
            }
            return Ok(Texture::new(device, &desc, shape, Some(linear), None, Some(place)));
        }
        let picture = device.memory.texture(&desc.picture()).map_err(failed)?;
        if let Some(data) = data {
            // SAFETY: the caller's word.
            let upload = unsafe { contents::upload(&device.memory, &desc, &shape, &picture, &data) }.map_err(failed)?;
            device.uploads.lock().push(upload);
        }
        Ok(Texture::new(device, &desc, shape, None, Some(picture), None))
    }

    pub fn now(&self) -> Now {
        self.now.lock().clone()
    }

    pub fn serial(&self) -> u64 {
        self.now.lock().serial
    }

    /// From now on it is this picture. (Present, for a back buffer.)
    pub fn moved(&self, picture: Picture) {
        let mut now = self.now.lock();
        now.serial += 1;
        let old = now.picture.replace(picture);
        drop(now);
        drop(old);
    }

    fn kind(&self) -> D3D11_RESOURCE_DIMENSION {
        match self.desc.dimension {
            Dimension::D1 => D3D11_RESOURCE_DIMENSION_TEXTURE1D,
            Dimension::D3 => D3D11_RESOURCE_DIMENSION_TEXTURE3D,
            _ => D3D11_RESOURCE_DIMENSION_TEXTURE2D,
        }
    }

    fn usage(&self) -> u32 {
        super::usage(self.desc.usage, self.desc.bind)
    }
}

impl Object for Texture {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        let own = match self.desc.dimension {
            Dimension::D1 => self.one.answers(iid, ID3D11Texture1D::IIDS),
            Dimension::D3 => self.three.answers(iid, ID3D11Texture3D1::IIDS),
            _ => self.two.answers(iid, ID3D11Texture2D1::IIDS),
        };
        let surface = self.desc.dimension != Dimension::D3 && self.desc.subresources() == 1;
        own.or_else(|| self.dxgi.answers(iid, IDXGIResource1::IIDS)).or_else(|| surface.then(|| self.surface.answers(iid, IDXGISurface2::IIDS))?)
    }
    counted!();
}
child! { Texture }
dxgi_resource! { Texture }

impl Class for Texture {
    fn is(table: *const c_void) -> bool {
        same(table, &TWO) || same(table, &ONE) || same(table, &THREE)
    }
}

impl ID3D11Texture1D::Methods for Texture {
    unsafe fn GetDesc(&self, desc: *mut D3D11_TEXTURE1D_DESC) {
        let d = &self.desc;
        // SAFETY: the program's pointer.
        unsafe { put(desc, D3D11_TEXTURE1D_DESC { Width: d.width, MipLevels: d.mips, ArraySize: d.layers, Format: d.format, Usage: d.usage, BindFlags: d.bind, CPUAccessFlags: d.cpu, MiscFlags: d.misc }) };
    }
}

/// The programs' descriptions in our words. `mips` may still be 0: all of them.
macro_rules! from {
    ($( $ty:ident($d:ident) = $dimension:ident { $( $field:ident: $value:expr ),* } )*) => { $(
        impl From<$ty> for Desc {
            fn from($d: $ty) -> Desc {
                let plain = Desc { dimension: Dimension::$dimension, width: $d.Width, height: 1, depth: 1, layers: 1, mips: $d.MipLevels, format: $d.Format, samples: 1, quality: 0, usage: $d.Usage, bind: $d.BindFlags, cpu: $d.CPUAccessFlags, misc: $d.MiscFlags, layout: D3D11_TEXTURE_LAYOUT_UNDEFINED };
                Desc { $( $field: $value, )* ..plain }
            }
        }
    )* };
}
from! {
    D3D11_TEXTURE1D_DESC(d) = D1 { layers: d.ArraySize }
    D3D11_TEXTURE2D_DESC(d) = D2 { height: d.Height, layers: d.ArraySize, samples: d.SampleDesc.Count, quality: d.SampleDesc.Quality }
    D3D11_TEXTURE2D_DESC1(d) = D2 { height: d.Height, layers: d.ArraySize, samples: d.SampleDesc.Count, quality: d.SampleDesc.Quality, layout: d.TextureLayout }
    D3D11_TEXTURE3D_DESC(d) = D3 { height: d.Height, depth: d.Depth }
    D3D11_TEXTURE3D_DESC1(d) = D3 { height: d.Height, depth: d.Depth, layout: d.TextureLayout }
}

impl From<&Desc> for D3D11_TEXTURE2D_DESC1 {
    fn from(d: &Desc) -> D3D11_TEXTURE2D_DESC1 {
        let samples = DXGI_SAMPLE_DESC { Count: d.samples, Quality: d.quality };
        D3D11_TEXTURE2D_DESC1 { Width: d.width, Height: d.height, MipLevels: d.mips, ArraySize: d.layers, Format: d.format, SampleDesc: samples, Usage: d.usage, BindFlags: d.bind, CPUAccessFlags: d.cpu, MiscFlags: d.misc, TextureLayout: d.layout }
    }
}

impl ID3D11Texture2D::Methods for Texture {
    unsafe fn GetDesc(&self, desc: *mut D3D11_TEXTURE2D_DESC) {
        let d = D3D11_TEXTURE2D_DESC1::from(&self.desc);
        // SAFETY: the program's pointer.
        unsafe { put(desc, D3D11_TEXTURE2D_DESC { Width: d.Width, Height: d.Height, MipLevels: d.MipLevels, ArraySize: d.ArraySize, Format: d.Format, SampleDesc: d.SampleDesc, Usage: d.Usage, BindFlags: d.BindFlags, CPUAccessFlags: d.CPUAccessFlags, MiscFlags: d.MiscFlags }) };
    }
}

impl ID3D11Texture2D1::Methods for Texture {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_TEXTURE2D_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, (&self.desc).into()) };
    }
}

impl From<&Desc> for D3D11_TEXTURE3D_DESC1 {
    fn from(d: &Desc) -> D3D11_TEXTURE3D_DESC1 {
        D3D11_TEXTURE3D_DESC1 { Width: d.width, Height: d.height, Depth: d.depth, MipLevels: d.mips, Format: d.format, Usage: d.usage, BindFlags: d.bind, CPUAccessFlags: d.cpu, MiscFlags: d.misc, TextureLayout: d.layout }
    }
}

impl ID3D11Texture3D::Methods for Texture {
    unsafe fn GetDesc(&self, desc: *mut D3D11_TEXTURE3D_DESC) {
        let d = D3D11_TEXTURE3D_DESC1::from(&self.desc);
        // SAFETY: the program's pointer.
        unsafe { put(desc, D3D11_TEXTURE3D_DESC { Width: d.Width, Height: d.Height, Depth: d.Depth, MipLevels: d.MipLevels, Format: d.Format, Usage: d.Usage, BindFlags: d.BindFlags, CPUAccessFlags: d.CPUAccessFlags, MiscFlags: d.MiscFlags }) };
    }
}

impl ID3D11Texture3D1::Methods for Texture {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_TEXTURE3D_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, (&self.desc).into()) };
    }
}

impl IDXGISurface::Methods for Texture {
    unsafe fn GetDesc(&self, desc: *mut DXGI_SURFACE_DESC) -> i32 {
        let d = &self.desc;
        // SAFETY: the program's pointer.
        unsafe { put(desc, DXGI_SURFACE_DESC { Width: d.width, Height: d.height, Format: d.format, SampleDesc: DXGI_SAMPLE_DESC { Count: d.samples, Quality: d.quality } }) }
    }
}
impl IDXGISurface1::Methods for Texture {}
impl IDXGISurface2::Methods for Texture {}
