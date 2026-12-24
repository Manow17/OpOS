//! The URB: what one stage leaves for the next, by handles.

use super::{Message, Seat};
use opos_gputypes::Error;

/// Bytes a handle counts.
pub const UNIT: usize = 64;

const WRITE: u32 = 7;
const READ: u32 = 8;

pub fn urb(m: &mut Message, seat: &mut Seat) -> Result<(), Error> {
    let write = match m.bits(3, 0) {
        WRITE => true,
        READ => false,
        _ => return Err(Error::Unsupported),
    };
    if !m.header() {
        return Err(Error::Invalid("a message to the URB without its handles"));
    }
    let offsets = m.bits(17, 17) as usize;
    let masks = m.bits(15, 15) as usize;
    let first = 1 + offsets + masks;
    let words = if write { m.length.saturating_sub(first) } else { m.answers() };
    m.expect(if write { first + words } else { first }, if write { 0 } else { words })?;
    if !(1..=8).contains(&words) {
        return Err(Error::Invalid("a message to the URB of no length or too long"));
    }
    for slot in m.slots().filter(|s| *s < 8) {
        let handle = (m.word(slot) & 0xffff) as usize;
        let own = if offsets == 1 { m.word(8 + slot) as usize } else { 0 };
        let mask = if masks == 1 { m.word((1 + offsets) * 8 + slot) >> 16 & 255 } else { 255 };
        // Sixteen bytes an offset.
        let start = handle * UNIT + (m.bits(14, 4) as usize + own) * 16;
        for n in (0..words).filter(|n| mask >> n & 1 == 1) {
            let place = seat.urb.get_mut(start + n * 4..start + n * 4 + 4).ok_or(Error::Invalid("a place beyond the URB"))?;
            if write {
                place.copy_from_slice(&m.word((first + n) * 8 + slot).to_le_bytes());
            } else {
                let value = u32::from_le_bytes([place[0], place[1], place[2], place[3]]);
                m.give_word(n * 8 + slot, value);
            }
        }
    }
    Ok(())
}
