//! The stream format structure (3.7.1), which a converter and the
//! controller's stream descriptor must both be given.

/// Sample rates with their base, multiple and divisor in a format word. A
/// rate's place is also its bit in the PCM parameter (7.3.4.7, table 139);
/// the parameter's bit for 384 kHz has no format word.
const RATES: [(u32, u16); 11] = [
    (8_000, 5 << 8),
    (11_025, BASE_44100 | 3 << 8),
    (16_000, 2 << 8),
    (22_050, BASE_44100 | 1 << 8),
    (32_000, 1 << 11 | 2 << 8),
    (44_100, BASE_44100),
    (48_000, 0),
    (88_200, BASE_44100 | 1 << 11),
    (96_000, 1 << 11),
    (176_400, BASE_44100 | 3 << 11),
    (192_000, 3 << 11),
];
const BASE_44100: u16 = 1 << 14;

/// Sample sizes with their code in a format word and their bit in the PCM
/// parameter.
const SIZES: [(u32, u16, u32); 3] = [(16, 1 << 4, 17), (24, 3 << 4, 19), (32, 4 << 4, 20)];

/// What a stream carries: PCM of 16, 24 or 32 bits in 1 to 16 channels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    word: u16,
    /// The bits a converter's PCM parameter needs for this format.
    needs: u32,
    /// Bytes of one sample in memory. Samples of 24 bits sit in the upper
    /// bits of 32 (4.5.1).
    container: u32,
}

impl Format {
    /// None: the format word cannot say this.
    pub fn new(rate: u32, bits: u32, channels: u32) -> Option<Format> {
        if !(1..=16).contains(&channels) {
            return None;
        }
        let place = RATES.iter().position(|r| r.0 == rate)?;
        let &(_, size, size_bit) = SIZES.iter().find(|s| s.0 == bits)?;
        Some(Format {
            word: RATES[place].1 | size | (channels - 1) as u16,
            needs: 1 << place | 1 << size_bit,
            container: if bits == 16 { 2 } else { 4 },
        })
    }

    /// The format word, for the converter and the stream descriptor.
    pub fn word(self) -> u16 {
        self.word
    }

    pub fn channels(self) -> u32 {
        (self.word & 15) as u32 + 1
    }

    /// Bytes of one sample of every channel, in memory.
    pub fn frame_bytes(self) -> u32 {
        self.container * self.channels()
    }

    /// Whether a converter with this PCM parameter takes the format.
    pub(crate) fn fits(self, pcm: u32) -> bool {
        self.needs & !pcm == 0
    }
}

/// Whether this PCM parameter has any rate and size there is a [`Format`] for.
pub(crate) fn any_fits(pcm: u32) -> bool {
    pcm & ((1 << RATES.len()) - 1) != 0 && SIZES.iter().any(|s| pcm & 1 << s.2 != 0)
}
