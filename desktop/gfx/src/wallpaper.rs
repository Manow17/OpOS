//! The desktop's wallpapers: gradients from the top-left corner to the
//! bottom-right one with soft glows of light, in integers (the same pixels
//! everywhere, at any size). The shell draws the one the desktop's
//! settings choose; Settings draws small copies to choose from.

use crate::image::Image;

/// A wallpaper.
pub struct Wallpaper {
    /// What Settings calls it.
    pub name: &'static str,
    /// The gradient's colours (0xRRGGBB) at the top-left corner and at the
    /// bottom-right one.
    top: u32,
    bottom: u32,
    /// Glows: (x, y, radius) in thousandths of the width, colour
    /// (0xRRGGBB), strength in 1/256.
    glows: &'static [(i64, i64, i64, u32, i64)],
}

/// The wallpapers; the first is the default.
pub const ALL: [Wallpaper; 4] = [
    Wallpaper { name: "Dusk", top: 0x1B2A_4A, bottom: 0x0B0E_1A, glows: &[(220, 180, 560, 0x3F6F_D8, 150), (820, 520, 520, 0x8E4F_C8, 120), (560, 80, 300, 0x2FA0_B4, 70)] },
    Wallpaper { name: "Lagoon", top: 0x0F34_40, bottom: 0x0512_16, glows: &[(180, 240, 580, 0x1FA8_A0, 140), (840, 480, 520, 0x2F78_D8, 120), (520, 60, 280, 0x6FD8_B8, 60)] },
    Wallpaper { name: "Ember", top: 0x3A1E_2A, bottom: 0x120A_10, glows: &[(240, 200, 560, 0xD870_4F, 130), (820, 540, 520, 0xC84F_7A, 110), (560, 80, 300, 0xE0A0_40, 60)] },
    Wallpaper { name: "Graphite", top: 0x2C30_38, bottom: 0x1416_1B, glows: &[(500, 300, 700, 0x5A62_70, 90)] },
];

/// Wallpaper `index` (the default for one out of range) drawn `w` by `h`.
pub fn draw(index: usize, w: u32, h: u32) -> Image {
    let wp = ALL.get(index).unwrap_or(&ALL[0]);
    let mut img = Image::new(w, h, 0xFF00_0000);
    let ch = |c: u32, s: u32| i64::from((c >> s) & 0xFF);
    let (w64, h64) = (i64::from(w), i64::from(h));
    for y in 0..h64 {
        let row = img.row_mut(y as u32);
        for (x, p) in row.iter_mut().enumerate() {
            let x = x as i64;
            // The base: from the top-left to the bottom-right.
            let k = ((x * 1000 / w64.max(1)) + (y * 1000 / h64.max(1)) * 2) / 3;
            let mut c = [0i64; 3];
            for (i, s) in [16, 8, 0].into_iter().enumerate() {
                c[i] = (ch(wp.top, s) * (1000 - k) + ch(wp.bottom, s) * k) / 1000;
            }
            for &(gx, gy, gr, col, strength) in wp.glows {
                let (dx, dy) = (x - gx * w64 / 1000, y - gy * w64 / 1000);
                let r = gr * w64 / 1000;
                let d2 = dx * dx + dy * dy;
                if d2 >= r * r {
                    continue;
                }
                // (1 - d²/r²)², in 1/65536.
                let f = 65536 - d2 * 65536 / (r * r);
                let f = f * f / 65536 * strength / 256;
                for (i, s) in [16, 8, 0].into_iter().enumerate() {
                    c[i] += (ch(col, s) - c[i]) * f / 65536;
                }
            }
            *p = 0xFF00_0000 | ((c[0].clamp(0, 255) as u32) << 16) | ((c[1].clamp(0, 255) as u32) << 8) | c[2].clamp(0, 255) as u32;
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wallpaper_is_opaque_and_differs() {
        let imgs: alloc::vec::Vec<Image> = (0..ALL.len()).map(|i| draw(i, 64, 40)).collect();
        for (i, a) in imgs.iter().enumerate() {
            assert!(a.pixels.iter().all(|p| p >> 24 == 0xFF), "{} has see-through pixels", ALL[i].name);
            for b in &imgs[i + 1..] {
                assert_ne!(a.pixels, b.pixels);
            }
        }
        // Out of range: the default.
        assert_eq!(draw(99, 64, 40).pixels, imgs[0].pixels);
    }
}
