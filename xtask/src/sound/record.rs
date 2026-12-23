//! What QEMU recorded: the WAV file read back, and samples found in it.
//! Piece 4 owns this file and adds the full comparison (which samples were
//! lost or repeated, a tone's frequency, level and distortion).

use super::{Do, Log, Opos, Scenario};
use std::path::Path;

/// 16-bit samples, the channels of a frame side by side.
#[derive(Debug, PartialEq)]
pub struct Recording {
    pub channels: usize,
    pub rate: u32,
    pub samples: Vec<i16>,
}

impl Recording {
    pub fn read(path: &Path) -> Result<Recording, String> {
        Self::parse(&crate::read(path)?).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Reads the WAV file QEMU's `wav` back end writes: a header of 44
    /// bytes, then the samples to the end of the file.
    ///
    /// QEMU 11.1 leaves both lengths in the header at 0, also after QMP's
    /// `quit` (tried on both controllers); the samples are then all there,
    /// where a killed QEMU loses up to 4 KiB of them, and even the header
    /// if nothing was played. So a length of 0 means "to the end", and that
    /// QEMU ended well is for the step to see (its exit code).
    fn parse(file: &[u8]) -> Result<Recording, String> {
        const HEADER: usize = 44;
        if file.is_empty() {
            return Err("the recording is empty: QEMU was killed, not ended with `quit`".into());
        }
        let u16_at = |o: usize| u16::from_le_bytes([file[o], file[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes([file[o], file[o + 1], file[o + 2], file[o + 3]]);
        if file.len() < HEADER || &file[..4] != b"RIFF" || &file[8..16] != b"WAVEfmt " || &file[36..40] != b"data" {
            return Err("not a WAV file as QEMU writes them".into());
        }
        let (format, channels, rate, bits) = (u16_at(20), usize::from(u16_at(22)), u32_at(24), u16_at(34));
        if format != 1 || bits != 16 || channels == 0 || rate == 0 {
            return Err(format!("format {format} with {channels} channels of {bits} bits at {rate} Hz, not 16-bit PCM"));
        }
        let data = &file[HEADER..];
        let length = match u32_at(40) as usize {
            0 => data.len(),
            n if n <= data.len() => n,
            n => return Err(format!("cut short: {} of {n} bytes of samples", data.len())),
        };
        if length % (2 * channels) != 0 {
            return Err(format!("{length} bytes of samples end within a frame"));
        }
        Ok(Recording { channels, rate, samples: data[..length].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect() })
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn is_silent(&self) -> bool {
        self.samples.iter().all(|&s| s == 0)
    }

    /// The first frame from which the recording holds exactly the samples
    /// `want` (whole frames), all of them in a row.
    #[allow(dead_code)] // Until piece 4 plays something.
    pub fn find_exact(&self, want: &[i16]) -> Option<usize> {
        if want.is_empty() || want.len() % self.channels != 0 {
            return None;
        }
        self.samples.windows(want.len()).step_by(self.channels).position(|w| w == want)
    }
}

pub fn scenarios() -> Vec<Scenario> {
    // OpOS boots beside a sound card nobody plays on.
    vec![Scenario::new("empty", Opos::Shell(&[Do::Type("echo sound-card-idle"), Do::Wait("sound-card-idle"), Do::Rest(500)]), nothing_played)]
}

fn nothing_played(r: &Recording, _: &Log) -> Result<Vec<String>, String> {
    if (r.channels, r.rate) != (2, 48_000) {
        return Err(format!("the WAV has {} channels at {} Hz", r.channels, r.rate));
    }
    if !r.is_silent() {
        return Err("sound came out of a machine that played nothing".into());
    }
    Ok(vec![format!("a valid WAV of {} silent frames", r.frames())])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as QEMU writes it, with `length` in its header.
    fn wav(samples: &[i16], length: u32) -> Vec<u8> {
        let mut f = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        f.extend(48_000u32.to_le_bytes());
        f.extend(192_000u32.to_le_bytes());
        f.extend(b"\x04\0\x10\0data");
        f.extend(length.to_le_bytes());
        f.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        f
    }

    #[test]
    fn qemus_files_are_read() {
        let samples = [1, -2, 300, -32768];
        let want = Recording { channels: 2, rate: 48_000, samples: samples.to_vec() };
        // With no length in the header, and with one.
        assert_eq!(Recording::parse(&wav(&samples, 0)).unwrap(), want);
        assert_eq!(Recording::parse(&wav(&samples, 8)).unwrap(), want);
        assert_eq!(Recording::parse(&wav(&samples, 4)).unwrap().samples, [1, -2]);
        let nothing = Recording::parse(&wav(&[], 0)).unwrap();
        assert!(nothing.is_silent() && nothing.frames() == 0);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = wav(&[1, 2, 3, 4], 0);
        for cut in 0..44 {
            assert!(Recording::parse(&good[..cut]).is_err(), "{cut} bytes were read");
        }
        assert!(Recording::parse(&good[..46]).unwrap_err().contains("within a frame"));
        assert!(Recording::parse(&wav(&[1, 2], 8)).unwrap_err().contains("cut short"));
        let mut float = good.clone();
        float[20] = 3;
        assert!(Recording::parse(&float).unwrap_err().contains("not 16-bit PCM"));
    }

    #[test]
    fn samples_are_found_on_whole_frames() {
        let r = Recording { channels: 2, rate: 48_000, samples: vec![0, 0, 0, 5, 6, 7, 8, 9] };
        assert_eq!(r.find_exact(&[6, 7, 8, 9]), Some(2));
        assert_eq!(r.find_exact(&[5, 6]), None, "found across two frames");
        assert_eq!(r.find_exact(&[6, 7, 8, 8]), None);
        assert_eq!(r.find_exact(&[]), None);
        assert_eq!(r.find_exact(&[0; 10]), None);
    }
}
