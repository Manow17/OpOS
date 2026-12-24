//! Putting a container together.

use crate::{Element, Form, HEADER, MinPrecision, Part, checksum};
use alloc::vec;
use alloc::vec::Vec;

fn put(bytes: &mut Vec<u8>, w: usize) {
    bytes.extend_from_slice(&(w as u32).to_le_bytes());
}

/// A container of these parts, in this order, with its sum.
pub fn write(parts: &[Part]) -> Vec<u8> {
    let mut out = b"DXBC".to_vec();
    out.resize(20, 0);
    let mut at = HEADER + 4 * parts.len();
    let size = at + parts.iter().map(|p| 8 + p.data.len()).sum::<usize>();
    [1, size, parts.len()].iter().for_each(|&w| put(&mut out, w));
    for p in parts {
        put(&mut out, at);
        at += 8 + p.data.len();
    }
    for p in parts {
        out.extend_from_slice(&p.name);
        put(&mut out, p.data.len());
        out.extend_from_slice(p.data);
    }
    seal(&mut out);
    out
}

/// Writes the right sum into a container's header, after a change.
pub fn seal(container: &mut [u8]) {
    if container.len() >= HEADER {
        let sum = checksum(&container[20..]);
        container[4..20].copy_from_slice(&sum);
    }
}

/// The data of a signature's part.
pub fn write_signature(form: Form, elements: &[Element]) -> Vec<u8> {
    let mut out = vec![];
    [elements.len(), 8].iter().for_each(|&w| put(&mut out, w));
    let mut name = 8 + form.stride() * elements.len();
    for e in elements {
        if form != Form::Plain {
            put(&mut out, e.stream as usize);
        }
        [name, e.index as usize, e.system as usize, e.component as usize, e.register as usize].iter().for_each(|&w| put(&mut out, w));
        out.extend_from_slice(&[e.mask, e.used, 0, 0]);
        if form == Form::Precise {
            put(&mut out, match e.precision {
                MinPrecision::Full => 0,
                MinPrecision::Float16 => 1,
                MinPrecision::Float10 => 2,
                MinPrecision::Sint16 => 4,
                MinPrecision::Uint16 => 5,
                MinPrecision::Any16 => 0xf0,
                MinPrecision::Any10 => 0xf1,
            });
        }
        name += e.name.len() + 1;
    }
    for e in elements {
        out.extend_from_slice(e.name.as_bytes());
        out.push(0);
    }
    out.resize(out.len().next_multiple_of(4), 0);
    out
}
