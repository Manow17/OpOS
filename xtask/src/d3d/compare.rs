//! What a program did in one run, and how two runs compare: lines must be
//! equal, a picture's channels within the steps its program allows.

use crate::gpu::waits;
use crate::png::Rgb;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// How a program ends (`helpers/judge.h`).
const FINE: &str = "exit=0x00000000";
const UNSUPPORTED: &str = "exit=0x0000004d";
/// The largest side of a picture.
const SIDE: u32 = 256;

/// Whose DLLs answered, as `judge.h` says on the first line.
pub const MICROSOFTS: &str = "judge: Microsoft's DLLs";
pub const BESIDE: &str = "judge: our DLLs, beside the program";
pub const SYSTEMS: &str = "judge: our DLLs, the system's";

#[derive(Clone, PartialEq, Debug)]
pub struct Picture {
    width: u32,
    height: u32,
    /// How far a channel may be off.
    steps: u8,
    /// Red first.
    pixels: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Answer {
    pub exit: String,
    pub out: String,
    pub err: String,
    pub pictures: BTreeMap<String, Picture>,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Same,
    /// Refused, as it may until these pieces are merged.
    Waits(Vec<u8>),
}

impl Picture {
    pub fn parse(data: &[u8]) -> Result<Picture, String> {
        let end = data.iter().position(|&b| b == b'\n').ok_or("no first line")?;
        let head = String::from_utf8_lossy(&data[..end]);
        let numbers: Vec<u32> = head.split(' ').map(|n| n.parse().map_err(|_| format!("{head:?}"))).collect::<Result<_, _>>()?;
        let [width, height, steps] = numbers[..] else { return Err(format!("{head:?}")) };
        let pixels = data[end + 1..].to_vec();
        if width.max(height) > SIDE || pixels.len() != width as usize * height as usize * 4 {
            return Err(format!("{width}x{height} in {} bytes", pixels.len()));
        }
        Ok(Picture { width, height, steps: u8::try_from(steps).map_err(|e| e.to_string())?, pixels })
    }

    /// Where `ours` is further off than this one's program allows.
    fn against(&self, ours: &Picture) -> Result<(), String> {
        if (self.width, self.height) != (ours.width, ours.height) {
            return Err(format!("{}x{}, not {}x{}", ours.width, ours.height, self.width, self.height));
        }
        let off = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        let all: Vec<u8> = self.pixels.chunks(4).zip(ours.pixels.chunks(4)).map(off).collect();
        let wrong: Vec<usize> = (0..all.len()).filter(|&n| all[n] > self.steps).collect();
        let Some(&first) = wrong.first() else { return Ok(()) };
        let (x, y) = (first % self.width as usize, first / self.width as usize);
        let at = |p: &Picture| p.pixels[first * 4..][..4].to_vec();
        Err(format!("{} pixels are more than {} off, at most {}; the first at {x}, {y}: {:?}, not {:?}", wrong.len(), self.steps, all.iter().max().unwrap_or(&0), at(ours), at(self)))
    }

    /// Without its alpha, for people to look at.
    pub fn png(&self) -> Vec<u8> {
        let mut image = Rgb::new(self.width, self.height);
        for (n, p) in self.pixels.chunks(4).enumerate() {
            image.set(n as u32 % self.width, n as u32 / self.width, [p[0], p[1], p[2]]);
        }
        crate::png::encode(&image)
    }
}

impl Answer {
    /// What the runner and the program `name` left in `folder`.
    pub fn read(folder: &Path, name: &str) -> Result<Answer, String> {
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(folder).map_err(|e| format!("reading {}: {e}", folder.display()))?.filter_map(Result::ok) {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file == "results.txt" || file.starts_with(&format!("{name}.")) && !file.ends_with(".exe") {
                files.insert(file, crate::read(&entry.path())?);
            }
        }
        Answer::from(name, &files)
    }

    /// The same from files' names and contents.
    pub fn from(name: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Answer, String> {
        let text = |file: &str| String::from_utf8_lossy(files.get(file).map_or(&[][..], Vec::as_slice)).replace('\r', "");
        let results = text("results.txt");
        let exit = results.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')).ok_or(format!("{name} did not run"))?;
        let mut pictures = BTreeMap::new();
        for (file, data) in files {
            if let Some(picture) = file.strip_prefix(&format!("{name}.")).and_then(|f| f.strip_suffix(".picture")) {
                pictures.insert(picture.to_string(), Picture::parse(data).map_err(|e| format!("{name}'s picture {picture}: {e}"))?);
            }
        }
        Ok(Answer { exit: exit.into(), out: text(&format!("{name}.out")), err: text(&format!("{name}.err")), pictures })
    }

    /// A reference has to come from Microsoft's DLLs, and from a program that
    /// ran to its end.
    pub fn is_microsofts(&self) -> Result<(), String> {
        self.came_from(MICROSOFTS)?;
        if self.exit == FINE { Ok(()) } else { Err(format!("{}\n{}{}", self.exit, self.out, self.err)) }
    }

    fn came_from(&self, whose: &str) -> Result<(), String> {
        let said = self.err.lines().next().unwrap_or("");
        if said == whose { Ok(()) } else { Err(format!("{:?} answered, not {:?} ({})", said, whose, self.exit)) }
    }

    /// Holds a run with our DLLs, `whose`, against this one with Microsoft's.
    /// `waits`: the pieces the program waits for that are `missing`.
    pub fn against(&self, ours: &Answer, whose: &str, missing: Vec<u8>) -> Result<Verdict, String> {
        ours.came_from(whose)?;
        if ours.exit == UNSUPPORTED {
            // As far as it came it must have been right.
            return match missing.is_empty() || !self.out.starts_with(&ours.out) {
                true => Err(format!("{}{}", ours.out, ours.err)),
                false => Ok(Verdict::Waits(missing)),
            };
        }
        let mut wrong = Vec::new();
        if ours.exit != self.exit {
            wrong.push(format!("{}, not {}: {}", ours.exit, self.exit, ours.err.trim()));
        }
        if let Some((n, (a, b))) = lines(&self.out).zip(lines(&ours.out)).enumerate().take(self.out.lines().count().max(ours.out.lines().count())).find(|(_, (a, b))| a != b) {
            wrong.push(format!("line {}: {b:?}, not {a:?}", n + 1));
        }
        for name in self.pictures.keys().chain(ours.pictures.keys().filter(|n| !self.pictures.contains_key(*n))) {
            match (self.pictures.get(name), ours.pictures.get(name)) {
                (Some(a), Some(b)) => wrong.extend(a.against(b).err().map(|e| format!("picture {name}: {e}"))),
                (a, _) => wrong.push(format!("picture {name}: only {} has it", if a.is_some() { "Microsoft's" } else { "ours" })),
            }
        }
        if wrong.is_empty() { Ok(Verdict::Same) } else { Err(wrong.join("\n")) }
    }
}

/// Its lines, and nothing for ever after.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().chain(std::iter::repeat("(the end)"))
}

/// The line for the step's log of a program that is the joined check `name`.
pub fn answered(name: &str, verdict: &Verdict) -> String {
    match verdict {
        Verdict::Same => waits::checked(name),
        Verdict::Waits(_) => format!("OPOS-UNSUPPORTED {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(steps: u8, red: u8) -> Picture {
        Picture { width: 2, height: 1, steps, pixels: vec![10, 20, 30, 40, red, 0, 0, 255] }
    }

    fn answer(exit: &str, out: &str, whose: &str, p: Option<Picture>) -> Answer {
        Answer { exit: exit.into(), out: out.into(), err: format!("{whose}\n"), pictures: p.into_iter().map(|p| ("p".to_string(), p)).collect() }
    }

    #[test]
    fn a_picture_is_read_back() {
        let p = Picture::parse(b"2 1 3\n\x0a\x14\x1e\x28\x07\0\0\xff").unwrap();
        assert_eq!(p, picture(3, 7));
        for bad in [&b"2 1 3\n123"[..], b"2 1\n12345678", b"300 1 1\n", b"what", b"-1 1 1\n"] {
            assert!(Picture::parse(bad).is_err());
        }
    }

    #[test]
    fn a_channel_may_be_off_by_what_its_program_says() {
        assert_eq!(picture(1, 7).against(&picture(0, 8)), Ok(()));
        assert!(picture(1, 7).against(&picture(200, 9)).unwrap_err().contains("the first at 1, 0"));
    }

    #[test]
    fn runs_compare() {
        let theirs = answer(FINE, "a\nb\n", MICROSOFTS, Some(picture(1, 7)));
        let with = |exit, out, p| theirs.against(&answer(exit, out, BESIDE, p), BESIDE, vec![114]);
        assert_eq!(with(FINE, "a\nb\n", Some(picture(1, 7))), Ok(Verdict::Same));
        assert_eq!(with(UNSUPPORTED, "a\n", None), Ok(Verdict::Waits(vec![114])));
        assert!(with(UNSUPPORTED, "b\n", None).is_err(), "it printed something else before");
        assert!(with(FINE, "a\n", Some(picture(1, 7))).unwrap_err().contains("line 2: \"(the end)\", not \"b\""));
        assert!(with(FINE, "a\nb\nc\n", Some(picture(1, 7))).unwrap_err().contains("line 3"));
        assert!(with(FINE, "a\nb\n", None).unwrap_err().contains("only Microsoft's"));
        assert!(with("exit=0xc0000005", "a\nb\n", Some(picture(1, 7))).is_err());
        assert!(theirs.against(&answer(UNSUPPORTED, "a\n", BESIDE, None), BESIDE, vec![]).is_err(), "nothing is missing any more");
        assert!(theirs.against(&answer(FINE, "a\nb\n", MICROSOFTS, Some(picture(1, 7))), BESIDE, vec![]).is_err(), "Windows's own DLLs answered");
        assert!(theirs.is_microsofts().is_ok() && answer(FINE, "", BESIDE, None).is_microsofts().is_err());
    }
}
