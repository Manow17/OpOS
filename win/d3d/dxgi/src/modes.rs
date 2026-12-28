//! The modes of a screen as DXGI lists them: user32's, and the usual smaller
//! sizes, which a full-screen window stretches. The order and what matches
//! are Windows 11's.

use crate::sys::{self, Mode};
use alloc::vec::Vec;
use opos_d3d_abi::dxgi::*;

const CURRENT: u32 = u32::MAX;

/// Sizes that games ask for.
const USUAL: [[u32; 2]; 20] = [
    [640, 480],
    [720, 480],
    [720, 576],
    [800, 600],
    [1024, 768],
    [1152, 864],
    [1176, 664],
    [1280, 720],
    [1280, 768],
    [1280, 800],
    [1280, 960],
    [1280, 1024],
    [1360, 768],
    [1366, 768],
    [1440, 900],
    [1600, 900],
    [1680, 1050],
    [1920, 1080],
    [1920, 1200],
    [2560, 1440],
];

/// What a screen can show.
pub struct Modes {
    /// Width, height, Hz.
    pub desktop: [u32; 3],
    all: Vec<[u32; 3]>,
}

/// Formats with modes; the first four are matched too.
const SHOWN: [DXGI_FORMAT; 6] = [
    DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R10G10B10A2_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
];

impl Modes {
    pub fn of(device: &[u16; 32]) -> Modes {
        let ask = |which| {
            let mut mode = Mode { device: [0; 32], version: [0; 2], size: size_of::<Mode>() as u16, extra: 0, others: [0; 25], width: 0, height: 0, flags: 0, hertz: 0, rest: [0; 8] };
            // SAFETY: a name that ends in zero, and a structure of the size it says.
            (unsafe { sys::EnumDisplaySettingsW(device.as_ptr(), which, &mut mode) } != 0).then_some([mode.width, mode.height, mode.hertz.max(1)])
        };
        let desktop = ask(CURRENT).unwrap_or([1024, 768, 60]);
        Modes::from(desktop, (0..).map_while(ask))
    }

    fn from(desktop: [u32; 3], more: impl Iterator<Item = [u32; 3]>) -> Modes {
        let [width, height, hertz] = desktop;
        let smaller = USUAL.iter().filter(|s| s[0] <= width && s[1] <= height).map(|s| [s[0], s[1], hertz]);
        let mut all: Vec<_> = more.chain(smaller).chain([desktop]).collect();
        all.sort_unstable();
        all.dedup();
        Modes { desktop, all }
    }

    /// The list for a format; `flags`: DXGI_ENUM_MODES_. A size below the
    /// screen's is also there centred and stretched, if it asks for scaling.
    pub fn list(&self, format: DXGI_FORMAT, flags: u32) -> Vec<DXGI_MODE_DESC1> {
        let mut out = Vec::new();
        for &[width, height, hertz] in self.all.iter().filter(|_| SHOWN.contains(&format)) {
            let smaller = [width, height] != self.desktop[..2];
            let scalings = if flags & DXGI_ENUM_MODES_SCALING != 0 && smaller { 0..=DXGI_MODE_SCALING_STRETCHED } else { 0..=0 };
            out.extend(scalings.map(|scaling| mode(width, height, hertz, format, scaling)));
        }
        out
    }

    /// The closest size, then the closest rate; what is 0 is the desktop's.
    /// `device`: there is one, whose format may stand in for none.
    pub fn closest(&self, like: &DXGI_MODE_DESC1, device: bool) -> Result<DXGI_MODE_DESC1, i32> {
        let rate = like.RefreshRate;
        let half = (like.Width == 0) != (like.Height == 0) || rate.Numerator != 0 && rate.Denominator == 0;
        if half || like.Format == DXGI_FORMAT_UNKNOWN && !device {
            return Err(DXGI_ERROR_INVALID_CALL);
        }
        let format = if like.Format == DXGI_FORMAT_UNKNOWN { DXGI_FORMAT_B8G8R8A8_UNORM } else { like.Format };
        if !SHOWN[..4].contains(&format) {
            return Err(DXGI_ERROR_NOT_FOUND);
        }
        let size = if like.Width == 0 { [self.desktop[0], self.desktop[1]] } else { [like.Width, like.Height] };
        let millihertz = if rate.Numerator == 0 { u64::from(self.desktop[2]) * 1000 } else { u64::from(rate.Numerator) * 1000 / u64::from(rate.Denominator) };
        let away = |m: &&[u32; 3]| (u64::from(m[0].abs_diff(size[0])) + u64::from(m[1].abs_diff(size[1])), (u64::from(m[2]) * 1000).abs_diff(millihertz));
        let &[width, height, hertz] = self.all.iter().min_by_key(away).unwrap_or(&self.desktop);
        let whole = [width, height] == self.desktop[..2];
        Ok(mode(width, height, hertz, format, if whole { DXGI_MODE_SCALING_UNSPECIFIED } else { DXGI_MODE_SCALING_STRETCHED }))
    }
}

fn mode(width: u32, height: u32, hertz: u32, format: DXGI_FORMAT, scaling: DXGI_MODE_SCALING) -> DXGI_MODE_DESC1 {
    DXGI_MODE_DESC1 {
        Width: width,
        Height: height,
        RefreshRate: DXGI_RATIONAL { Numerator: hertz, Denominator: 1 },
        Format: format,
        ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER_PROGRESSIVE,
        Scaling: scaling,
        Stereo: Default::default(),
    }
}

/// The older structure, without stereo.
pub fn older(m: &DXGI_MODE_DESC1) -> DXGI_MODE_DESC {
    DXGI_MODE_DESC { Width: m.Width, Height: m.Height, RefreshRate: m.RefreshRate, Format: m.Format, ScanlineOrdering: m.ScanlineOrdering, Scaling: m.Scaling }
}

/// And back.
pub fn newer(m: &DXGI_MODE_DESC) -> DXGI_MODE_DESC1 {
    DXGI_MODE_DESC1 { Width: m.Width, Height: m.Height, RefreshRate: m.RefreshRate, Format: m.Format, ScanlineOrdering: m.ScanlineOrdering, Scaling: m.Scaling, Stereo: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes() -> Modes {
        Modes::from([1920, 1080, 60], [[1920, 1080, 60], [1920, 1080, 30], [800, 600, 75]].into_iter())
    }

    #[test]
    fn lists_are_in_order() {
        let (plain, scaled) = (modes().list(DXGI_FORMAT_R8G8B8A8_UNORM, 0), modes().list(DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_ENUM_MODES_SCALING));
        let size = |m: &DXGI_MODE_DESC1| (m.Width, m.Height, m.RefreshRate.Numerator);
        assert!(plain.windows(2).all(|two| size(&two[0]) < size(&two[1])));
        assert_eq!((size(&plain[0]), size(plain.last().unwrap())), ((640, 480, 60), (1920, 1080, 60)));
        // All but the two of the whole screen come three times.
        assert_eq!(scaled.len(), (plain.len() - 2) * 3 + 2);
        assert!(modes().list(DXGI_FORMAT_R8_UNORM, 0).is_empty());
    }

    #[test]
    fn the_closest_mode_is_windows_choice() {
        let find = |width, height, rate: [u32; 2], format| {
            let like = DXGI_MODE_DESC1 { Width: width, Height: height, RefreshRate: DXGI_RATIONAL { Numerator: rate[0], Denominator: rate[1] }, Format: format, ..Default::default() };
            modes().closest(&like, false).map(|m| [m.Width, m.Height, m.RefreshRate.Numerator, m.Scaling])
        };
        let rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
        assert_eq!(find(0, 0, [0, 0], rgba), Ok([1920, 1080, 60, 0]));
        assert_eq!(find(801, 601, [0, 1], rgba), Ok([800, 600, 60, 2]));
        assert_eq!(find(800, 600, [74_990, 1000], rgba), Ok([800, 600, 75, 2]));
        assert_eq!(find(700, 500, [0, 0], rgba), Ok([720, 480, 60, 2]));
        assert_eq!(find(99_999, 99_999, [24, 1], rgba), Ok([1920, 1080, 30, 0]));
        assert_eq!(find(800, 0, [0, 0], rgba), Err(DXGI_ERROR_INVALID_CALL));
        assert_eq!(find(800, 600, [60, 0], rgba), Err(DXGI_ERROR_INVALID_CALL));
        assert_eq!(find(800, 600, [0, 0], DXGI_FORMAT_UNKNOWN), Err(DXGI_ERROR_INVALID_CALL));
        assert_eq!(find(800, 600, [0, 0], DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), Err(DXGI_ERROR_NOT_FOUND));
    }
}
