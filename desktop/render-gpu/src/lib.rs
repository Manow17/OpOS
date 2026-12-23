//! `opos-render-gpu`: draws the compositor's scene (`opos_gfx::Scene`)
//! through the graphics layer: a texture for each layer's picture, uploads of
//! what changed, pipelines for pictures, shadows and blur. A library of its
//! own, so that it is tested on the host (piece 13).

#![no_std]
