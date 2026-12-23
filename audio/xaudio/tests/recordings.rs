//! The engine against Windows's: every scene of `tests/windows/*.xs` is played
//! here and compared with what `record.cpp` printed there (`*.txt`), callbacks,
//! states, refusals and samples.
//!
//! Samples must be the same, resampled and filtered ones too, but for the sign
//! of a zero and what is lost in numbers too small to be normal ones.
//!
//! `OPOS_XAUDIO_SCENES` names another folder of scenes and recordings.

mod replay;

use std::path::Path;

/// Far below what any device can play. Windows's processor makes zeros of
/// numbers under 2^-126 on the way, here only the results are.
const NOTHING: f32 = 1.0 / (1u128 << 120) as f32;

fn samples(words: &[&str]) -> Option<Vec<f32>> {
    let mut samples = Vec::new();
    for word in words {
        let (bits, count) = word.split_once('*').unwrap_or((word, "1"));
        let sample = f32::from_bits(u32::from_str_radix(bits, 16).ok()?);
        samples.extend(std::iter::repeat_n(sample, count.parse().ok()?));
    }
    Some(samples)
}

/// The words of a log line that are no samples, and the samples.
fn parts(line: &str) -> (Vec<&str>, Vec<f32>) {
    let words: Vec<&str> = line.split_whitespace().collect();
    let head = match words[0] {
        "t" => 4 + words[4..].iter().take_while(|word| ["silent", "off"].contains(word)).count(),
        "m" => 3,
        _ => words.len(),
    };
    (words[..head].to_vec(), samples(&words[head..]).unwrap())
}

/// Why two lines are not the same.
fn compare(theirs: &str, ours: &str) -> Result<(), String> {
    let ((head, theirs), (our_head, ours)) = (parts(theirs), parts(ours));
    if head != our_head || theirs.len() != ours.len() {
        return Err(String::new());
    }
    let differs = |(x, y): (&f32, &f32)| x != y && (x.is_nan() != y.is_nan() || (x - y).abs() >= NOTHING);
    match theirs.iter().zip(&ours).position(differs) {
        Some(i) => Err(format!("sample {i}: {:e} there, {:e} here", theirs[i], ours[i])),
        None => Ok(()),
    }
}

/// The scenes of a file, each from its "scene" line on.
fn scenes(text: &str) -> Vec<String> {
    let mut scenes: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with("scene ") {
            scenes.push(String::new());
        }
        if let Some(scene) = scenes.last_mut() {
            *scene += line;
            scene.push('\n');
        }
    }
    scenes
}

/// Compares every scene of one file; what is wrong with each.
fn check(file: &Path) -> (usize, Vec<String>) {
    let scenes = scenes(&std::fs::read_to_string(file).unwrap());
    let recording = std::fs::read_to_string(file.with_extension("txt")).unwrap().replace('\r', "");
    let recorded: Vec<&str> = recording.split_inclusive("\nend\n").map(|r| r.trim_end_matches("end\n")).collect();
    assert_eq!(scenes.len(), recorded.len(), "{file:?} was not recorded after its last change");
    let mut wrong = Vec::new();
    for (scene, recorded) in scenes.iter().zip(&recorded) {
        let (name, theirs) = recorded.split_once('\n').unwrap();
        assert_eq!(scene.lines().next().unwrap().split_whitespace().nth(1), name.split_whitespace().nth(1), "{file:?}");
        let ours = replay::play(scene);
        let (theirs, ours): (Vec<&str>, Vec<&str>) = (theirs.lines().map(str::trim_end).collect(), ours.lines().collect());
        for i in 0..theirs.len().max(ours.len()) {
            let (a, b) = (theirs.get(i).copied().unwrap_or("nothing"), ours.get(i).copied().unwrap_or("nothing"));
            if let Err(why) = compare(a, b) {
                let short = |line: &str| line.chars().take(300).collect::<String>();
                wrong.push(format!("{}: line {}: {why}\n  Windows: {}\n  OpOS:    {}", name.trim(), i + 1, short(a), short(b)));
                break;
            }
        }
    }
    (scenes.len(), wrong)
}

#[test]
fn the_engine_does_what_windows_does() {
    let folder = std::env::var("OPOS_XAUDIO_SCENES").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/windows").into());
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.retain(|file| file.extension().is_some_and(|e| e == "xs"));
    files.sort();
    let (mut count, mut wrong) = (0, Vec::new());
    for file in &files {
        let (scenes, bad) = check(file);
        count += scenes;
        wrong.extend(bad.iter().map(|bad| format!("{}: {bad}", file.file_name().unwrap().display())));
    }
    println!("{} files, {count} scenes, {} wrong", files.len(), wrong.len());
    assert!(count > 0 && wrong.is_empty(), "{} of {count} scenes differ:\n{}", wrong.len(), wrong.join("\n"));
}
