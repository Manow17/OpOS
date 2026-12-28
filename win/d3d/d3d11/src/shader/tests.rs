use super::Streams;
use alloc::vec::Vec;
use opos_d3d_abi::d3d11::*;
use opos_gputypes::front::{Number, Semantic, slot};

fn output(name: &str, mask: u8, stream: u8, slot: u32, at: u8) -> Semantic {
    Semantic { name: name.into(), index: 0, register: 0, mask, used: mask, number: Number::Float, system: 0, stream, precision: 0, slot, at }
}

/// Gaps, parts of an output, and outputs of another stream.
#[test]
fn stream_output_finds_what_it_writes() {
    let outputs = [output("SV_Position", 15, 0, 0, 0), output("UV", 12, 0, 1, 2), output("COLOR", 7, 1, slot::STREAM, 0)];
    let entry = |stream, name: Option<&core::ffi::CStr>, first, count, buffer| D3D11_SO_DECLARATION_ENTRY { Stream: stream, SemanticName: name.map_or(core::ptr::null(), |n| n.as_ptr().cast()), StartComponent: first, ComponentCount: count, OutputSlot: buffer, ..Default::default() };
    let read = |entries: &[D3D11_SO_DECLARATION_ENTRY], strides: &[u32]| {
        // SAFETY: names that end.
        unsafe { Streams { entries, strides, drawn: D3D11_SO_NO_RASTERIZED_STREAM }.read(&outputs) }
    };
    let entries = [entry(0, Some(c"sv_position"), 1, 3, 0), entry(0, None, 0, 6, 0), entry(0, Some(c"uv"), 1, 1, 0), entry(1, Some(c"COLOR"), 0, 3, 2)];
    let out = read(&entries, &[40, 0, 12]).unwrap();
    assert_eq!((out.strides, out.drawn), ([40, 0, 12, 0], None));
    let read_back: Vec<_> = out.entries.iter().map(|e| (e.stream, e.from, e.first, e.count, e.buffer)).collect();
    // UV lies in its place's third component on.
    assert_eq!(read_back, [(0, Some(0), 1, 3, 0), (0, None, 0, 6, 0), (0, Some(1), 3, 1, 0), (1, Some(slot::STREAM), 0, 3, 2)]);

    assert!(read(&entries, &[36, 0, 12]).is_none(), "40 bytes do not fit into 36");
    assert!(read(&[entry(0, Some(c"UV"), 0, 2, 0), entry(1, Some(c"COLOR"), 0, 3, 0)], &[20]).is_none(), "two streams into one buffer");
}
