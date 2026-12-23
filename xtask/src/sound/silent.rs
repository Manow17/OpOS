//! The rule for test programs that run on Windows too: they make no sound
//! and change no sound setting of the person whose PC it is
//! (docs/ARCHITECTURE.md, "Against Windows, silently"). [`check`] reads a
//! program's source and refuses what the rule forbids. A program that needs
//! it says `// opos only: why` on a line of its own and is then run in OpOS
//! alone ([`opos_only`]).
//!
//! It reads names, not meaning: a call through GetProcAddress goes unseen,
//! and so do samples that are not zero. It is there to catch a slip.

/// Functions and methods no program may call, and why. A method is found
/// in C too (`ISimpleAudioVolume_SetMute(`, `lpVtbl->SetMute(`).
const CALLS: &[(&str, &str)] = &[
    ("MessageBeep", "plays a system sound"),
    ("Beep", "sounds"),
    ("mciSendStringA", "plays through the host's devices"),
    ("mciSendStringW", "plays through the host's devices"),
    ("mciSendString", "plays through the host's devices"),
    ("mciSendCommandA", "plays through the host's devices"),
    ("mciSendCommandW", "plays through the host's devices"),
    ("mciSendCommand", "plays through the host's devices"),
    ("midiOutShortMsg", "plays notes"),
    ("midiOutLongMsg", "plays notes"),
    ("midiStreamOut", "plays notes"),
    ("waveOutSetVolume", "sets a volume"),
    ("midiOutSetVolume", "sets a volume"),
    ("auxSetVolume", "sets a volume"),
    ("mixerSetControlDetails", "sets a volume"),
    ("SetMasterVolume", "sets a volume"),
    ("SetMasterVolumeLevel", "sets the PC's volume"),
    ("SetMasterVolumeLevelScalar", "sets the PC's volume"),
    ("SetChannelVolume", "sets a volume"),
    ("SetChannelVolumeLevel", "sets the PC's volume"),
    ("SetChannelVolumeLevelScalar", "sets the PC's volume"),
    ("SetAllVolumes", "sets a volume"),
    ("SetMute", "sets a mute"),
    ("VolumeStepUp", "sets the PC's volume"),
    ("VolumeStepDown", "sets the PC's volume"),
    ("SetDefaultEndpoint", "sets the default device"),
    ("SetSpeakerConfig", "sets the PC's speakers"),
];

/// Names no program may use, and why.
const NAMES: &[(&str, &str)] = &[
    ("AUDCLNT_SHAREMODE_EXCLUSIVE", "silences what is playing"),
    ("eCommunications", "turns other programs down"),
    ("AudioCategory_Communications", "turns other programs down"),
    ("WAVE_MAPPED_DEFAULT_COMMUNICATION_DEVICE", "turns other programs down"),
    ("SND_ALIAS", "plays a system sound"),
    ("SND_ALIAS_ID", "plays a system sound"),
];

const PLAY_SOUND: &[&str] = &["PlaySound", "PlaySoundA", "PlaySoundW", "sndPlaySound", "sndPlaySoundA", "sndPlaySoundW"];

/// Why program `source` runs in OpOS only, if its `// opos only: why` line
/// says so.
pub fn opos_only(source: &str) -> Option<&str> {
    source.lines().find_map(|l| l.trim().strip_prefix("// opos only:")).map(str::trim).filter(|why| !why.is_empty())
}

/// Whether program `name` may run on Windows, or says it does not; the
/// error names what its source does that is forbidden there.
pub fn check(name: &str, source: &str) -> Result<(), String> {
    if opos_only(source).is_some() {
        return Ok(());
    }
    let code = code_only(source);
    let mut why = Vec::new();
    let persists_not = names(&code).any(|(_, n)| n == "AUDCLNT_STREAMFLAGS_NOPERSIST");
    for (at, word) in names(&code) {
        let mut refuse = |what: String| why.push(format!("line {}: {what}", 1 + code[..at].matches('\n').count()));
        if let Some((_, reason)) = NAMES.iter().find(|(n, _)| *n == word) {
            refuse(format!("{word} {reason}"));
        }
        let Some(arguments) = arguments(&code[at + word.len()..]) else { continue };
        // `IAudioClient_Initialize` is the C name of a method.
        let method = word.rsplit('_').next().unwrap_or(word);
        if let Some((_, reason)) = CALLS.iter().find(|(n, _)| *n == method) {
            refuse(format!("{word} {reason}"));
        }
        // A sound that is not found plays the default one, unless told not
        // to; PlaySound(NULL, ...) only stops.
        let stops = ["NULL", "0", "nullptr"].contains(&arguments.split(',').next().unwrap_or("").trim());
        if PLAY_SOUND.contains(&word) && !stops && !names(arguments).any(|(_, n)| n == "SND_NODEFAULT") {
            refuse(format!("{word} without SND_NODEFAULT may play a system sound"));
        }
        let opens = method == "InitializeSharedAudioStream" || method == "Initialize" && arguments.contains("AUDCLNT_");
        if opens && !persists_not {
            refuse(format!("{word} without AUDCLNT_STREAMFLAGS_NOPERSIST leaves a volume in the registry"));
        }
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(format!("{name} may not run on Windows:\n  {}\n  (a program that needs this says `// opos only: why`)", why.join("\n  ")))
}

/// The identifiers of `code` with their places.
fn names(code: &str) -> impl Iterator<Item = (usize, &str)> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + code[at..].find(part)?;
        at = start + code[start..].find(|c| !part(c)).unwrap_or(code.len() - start);
        Some((start, &code[start..at]))
    })
}

/// What is between the brackets if `rest`, the text after a name, is a
/// call's.
fn arguments(rest: &str) -> Option<&str> {
    let inside = rest.trim_start().strip_prefix('(')?;
    let mut depth = 1;
    let end = inside.find(|c| {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        depth == 0
    });
    Some(&inside[..end.unwrap_or(inside.len())])
}

/// `source` with its comments, strings and character constants blanked;
/// lines stay lines.
fn code_only(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                while chars.next_if(|&c| c != '\n').is_some() {}
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push(c);
                    }
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            '"' | '\'' => {
                out.push(c);
                // A string ends at its line's end at the latest: an
                // apostrophe in `#error don't` opens nothing.
                while let Some(s) = chars.next_if(|&s| s != '\n') {
                    if s == '\\' {
                        // An escaped line break goes on; the line counts.
                        if chars.next() == Some('\n') {
                            out.push('\n');
                        }
                    } else if s == c {
                        break;
                    }
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(source: &str) -> String {
        check("t", source).expect_err(source)
    }

    #[test]
    fn what_sounds_is_refused() {
        for call in [
            "MessageBeep(MB_OK);",
            "Beep (440, 100);",
            "waveOutSetVolume(h, 0);",
            "ISimpleAudioVolume_SetMasterVolume(v, 1.0f, NULL);",
            "v->lpVtbl->SetMute(v, TRUE, NULL);",
            "volume->SetMasterVolumeLevelScalar(1.0f, nullptr);",
            "x = AUDCLNT_SHAREMODE_EXCLUSIVE;",
            "e->GetDefaultAudioEndpoint(eRender, eCommunications, &d);",
            "PlaySoundW(L\"SystemAsterisk\", NULL, SND_ALIAS | SND_NODEFAULT);",
            "PlaySoundA(\"none.wav\", NULL, SND_FILENAME);",
            "c->Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, f, NULL);",
        ] {
            refused(call);
        }
        assert!(refused("int a;\n/* two\nlines */\nMessageBeep(0);").contains("line 4: MessageBeep plays"));
    }

    #[test]
    fn what_is_silent_is_not() {
        for fine in [
            "// MessageBeep(0) is not called\n/* Beep(1, 2) */",
            "puts(\"MessageBeep(0) \\\" Beep(1, 2)\");",
            "FARPROC p = GetProcAddress(u, \"MessageBeep\"); printf(\"%d\", p != 0);",
            "UINT (WINAPI *f)(UINT) = MessageBeep;",
            "MyBeep(1); Beeper(2);",
            "PlaySoundW(NULL, NULL, 0);",
            "PlaySoundA(wav, NULL, SND_MEMORY | SND_NODEFAULT);",
            "voice->SetVolume(0.5f);",
            "c->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 0, 0, f, NULL);",
            "Initialize(3);",
        ] {
            assert_eq!(check("t", fine), Ok(()), "{fine}");
        }
    }

    #[test]
    fn a_program_may_say_it_is_opos_only() {
        assert_eq!(check("t", "// opos only: it is heard in the WAV\nMessageBeep(0);"), Ok(()));
        assert_eq!(opos_only("  // opos only: heard\n"), Some("heard"));
        // It must say why.
        refused("// opos only:\nMessageBeep(0);");
    }

    #[test]
    fn the_programs_there_are_pass() {
        let dir = crate::root().join("win/tests/c");
        let mut read = 0;
        for f in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            if f.extension().is_some_and(|e| e == "c" || e == "cpp") {
                let source = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
                check(&f.display().to_string(), &source).unwrap();
                read += 1;
            }
        }
        assert!(read > 100, "{read} programs in {}", dir.display());
    }
}
