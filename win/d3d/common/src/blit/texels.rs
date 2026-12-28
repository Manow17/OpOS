//! Depth and stencil in one texel. The layer has them in two planes; Direct3D 11
//! shows them together in Map and takes them so in UpdateSubresource: D24S8 with
//! stencil in the high byte of 4 bytes, D32S8 with stencil in the 5th of 8.

/// A row of both planes, as `Command::Download` gives them (4 bytes of depth, one
/// of stencil), as one of whole texels. `texel`: 4 or 8, as `Shape::bytes` says.
pub fn join(depth: &[u8], stencil: &[u8], texel: u32, to: &mut [u8]) {
    let texels = to.chunks_exact_mut(if texel == 8 { 8 } else { 4 });
    for ((to, depth), &stencil) in texels.zip(depth.as_chunks::<4>().0).zip(stencil) {
        match to {
            [a, b, c, high] => ([*a, *b, *c], *high) = ([depth[0], depth[1], depth[2]], stencil),
            to => {
                to[..4].copy_from_slice(depth);
                to[4..].copy_from_slice(&[stencil, 0, 0, 0]);
            }
        }
    }
}

/// The other way round, for `Command::Upload`.
pub fn split(from: &[u8], texel: u32, depth: &mut [u8], stencil: &mut [u8]) {
    let texels = from.chunks_exact(if texel == 8 { 8 } else { 4 });
    for ((from, depth), stencil) in texels.zip(depth.as_chunks_mut::<4>().0).zip(stencil) {
        match from {
            [a, b, c, high] => (*depth, *stencil) = ([*a, *b, *c, 0], *high),
            from => {
                depth.copy_from_slice(&from[..4]);
                *stencil = from[4];
            }
        }
    }
}
