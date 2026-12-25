//! What lies between the vertices and the rasterizer (tessellation, geometry
//! shaders, stream output), and what clears and resolves say of their values.

use crate::Buffer;
use crate::shader::Shader;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// `GraphicsDesc::middle`. A back end whose `Info` lacks a stage refuses it.
#[derive(Clone, Default)]
pub struct Middle {
    pub hull: Option<[Arc<Shader>; 2]>, // once a point (Shape::Hull), once a patch (Shape::Patch)
    pub domain: Option<Arc<Shader>>,
    pub geometry: Option<Arc<Shader>>,
    pub out: Option<StreamOut>, // of the last of these stages, or of the vertices
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct StreamOut {
    pub entries: Vec<OutEntry>, // at most 128
    pub strides: [u32; 4], // bytes; 0: no such buffer
    pub drawn: Option<u8>, // the stream that is rasterized; None: none is
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct OutEntry { pub stream: u8, pub from: Option<u32>, pub first: u8, pub count: u8, pub buffer: u8 } // from: a slot; None: `count` words stay as they are

/// Where one stream-output buffer goes.
#[derive(Clone)]
pub struct Output { pub buffer: Buffer, pub filled: Buffer } // filled: a u64, the bytes written so far; draws read it and add to it
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ClearValue { Float([f32; 4]), Bits([u32; 4]) } // Bits: the low bits of each channel, unconverted
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResolveHow { Average, Min, Max, First }
