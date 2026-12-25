//! The states in a shader of Direct3D 9, as words of a [`Key`](crate::Key).

use alloc::sync::Arc;
use opos_sm3::{Fetch, Fog, FogMode, PixelKey, State, VertexKey};

const VERTEX: u32 = 0;
const PIXEL: u32 = 1;

const FETCHES: [Fetch; 6] = [Fetch::Float, Fetch::Uint, Fetch::Sint, Fetch::Udec3, Fetch::Dec3n, Fetch::Missing];
const FOGS: [Fog; 8] = {
    use FogMode::*;
    const fn table(mode: FogMode, w: bool) -> Fog {
        Fog::Table { mode, w }
    }
    [Fog::None, Fog::Vertex, table(Exp, false), table(Exp, true), table(Exp2, false), table(Exp2, true), table(Linear, false), table(Linear, true)]
};

/// What becomes `Key::state`.
pub fn words(state: &State) -> Arc<[u32]> {
    match state {
        State::Vertex(k) => {
            let fetch = |some: &[Fetch]| some.iter().rev().fold(0, |all, f| all << 4 | FETCHES.iter().position(|a| a == f).unwrap_or(0) as u32);
            let flags = u32::from(k.planes) | u32::from(k.points) << 8 | u32::from(k.sprites) << 9;
            Arc::new([VERTEX, fetch(&k.fetch[..8]), fetch(&k.fetch[8..]), flags])
        }
        State::Pixel(k) => {
            let fog = FOGS.iter().position(|f| *f == k.fog).unwrap_or(0) as u32;
            let flags = u32::from(k.alpha) | fog << 8 | u32::from(k.flat) << 16 | u32::from(k.sprites) << 17 | u32::from(k.projected) << 24;
            Arc::new([PIXEL, flags, u32::from(k.shadow) | u32::from(k.shapes) << 16])
        }
    }
}

/// What [`words`] made them of; none for other words.
pub fn state(words: &[u32]) -> Option<State> {
    match *words {
        [VERTEX, low, high, flags] => {
            let mut fetch = [Fetch::Float; 16];
            for (i, f) in fetch.iter_mut().enumerate() {
                *f = *FETCHES.get(([low, high][i / 8] >> (4 * (i % 8)) & 15) as usize)?;
            }
            Some(State::Vertex(VertexKey { fetch, planes: flags as u8, points: flags >> 8 & 1 != 0, sprites: flags >> 9 & 1 != 0 }))
        }
        [PIXEL, flags, textures] => {
            let fog = *FOGS.get((flags >> 8 & 255) as usize)?;
            let (flat, sprites) = (flags >> 16 & 1 != 0, flags >> 17 & 1 != 0);
            Some(State::Pixel(PixelKey { alpha: flags as u8, fog, flat, sprites, shadow: textures as u16, shapes: (textures >> 16) as u16, projected: (flags >> 24) as u8 }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_come_back_from_their_words() {
        for i in 0..4096_usize {
            let fetch = core::array::from_fn(|n| FETCHES[(i * (n + 3) + n) % 6]);
            let vertex = State::Vertex(VertexKey { fetch, planes: i as u8, points: i & 256 != 0, sprites: i & 512 != 0 });
            let fog = FOGS[i % 8];
            let pixel = State::Pixel(PixelKey { alpha: (i / 8) as u8, fog, flat: i & 1 != 0, sprites: i & 2 != 0, shadow: (i * 77) as u16, shapes: (i * 99) as u16, projected: (i * 5) as u8 });
            for s in [vertex, pixel] {
                assert_eq!(state(&words(&s)), Some(s));
            }
        }
        assert_eq!(state(&[]), None);
        assert_eq!(state(&[VERTEX, 15, 0, 0]), None);
        assert_eq!(state(&[PIXEL, 9 << 8, 0]), None);
    }
}
