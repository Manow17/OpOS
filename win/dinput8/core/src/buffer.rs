//! Buffered data: the changes since the program last asked, with the tick
//! they came at and a number that grows over all of a program's devices.

use alloc::collections::VecDeque;

/// DIDEVICEOBJECTDATA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub offset: u32,
    pub data: u32,
    pub time: u32,
    pub sequence: u32,
    pub app_data: usize,
}

/// A program may ask for any DIPROP_BUFFERSIZE and is given it back; no
/// more than this many events are really kept.
const MOST: usize = 1 << 16;

#[derive(Default)]
pub struct Buffer {
    size: u32,
    events: VecDeque<Event>,
    lost: bool,
}

impl Buffer {
    /// DIPROP_BUFFERSIZE; 0: the device is not buffered.
    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn set_size(&mut self, size: u32) {
        *self = Buffer { size, ..Buffer::default() };
    }

    pub fn clear(&mut self) {
        self.set_size(self.size);
    }

    /// Adds a change. As on Windows a buffer of n holds n - 1, and a full
    /// one loses its oldest.
    pub fn push(&mut self, event: Event) {
        if self.size == 0 {
            return;
        }
        self.events.push_back(event);
        if self.events.len() >= (self.size as usize).min(MOST) {
            self.events.pop_front();
            self.lost = true;
        }
    }

    /// Up to `count` events, oldest first, and whether any were lost
    /// since the last answer. `peek` leaves everything as it is.
    pub fn read(&mut self, count: u32, peek: bool, mut each: impl FnMut(usize, &Event)) -> (u32, bool) {
        let n = self.events.len().min(count as usize);
        for (i, event) in self.events.iter().take(n).enumerate() {
            each(i, event);
        }
        let lost = self.lost;
        if !peek {
            self.events.drain(..n);
            self.lost = false;
        }
        (n as u32, lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn event(sequence: u32) -> Event {
        Event { offset: 0, data: 0x80, time: 0, sequence, app_data: usize::MAX }
    }
    fn read(b: &mut Buffer, count: u32, peek: bool) -> (Vec<u32>, bool) {
        let mut got = Vec::new();
        let (n, lost) = b.read(count, peek, |i, e| {
            assert_eq!(i, got.len());
            got.push(e.sequence);
        });
        assert_eq!(n as usize, got.len());
        (got, lost)
    }

    #[test]
    fn events_come_in_order_and_overflow_is_told_once() {
        let mut b = Buffer::default();
        b.push(event(0));
        assert_eq!(read(&mut b, 9, false), (Vec::new(), false));
        b.set_size(4);
        (1..=6).for_each(|i| b.push(event(i)));
        assert_eq!(read(&mut b, 2, true), ([4, 5].into(), true));
        assert_eq!(read(&mut b, 2, false), ([4, 5].into(), true));
        assert_eq!(read(&mut b, u32::MAX, false), ([6].into(), false));
        b.push(event(6));
        b.clear();
        assert_eq!((read(&mut b, 9, false), b.size()), ((Vec::new(), false), 4));
    }
}
