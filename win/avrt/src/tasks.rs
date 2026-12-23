//! The tasks a thread can join: those of Windows's registry (Multimedia\
//! SystemProfile\Tasks), with the same priorities.

/// The highest priority a program's thread gets.
const HIGHEST: i32 = 23;

pub struct Task {
    name: &'static str,
    /// Medium: 15 and the registry's Priority. High: [`HIGHEST`].
    middle: i32,
}

const fn medium(name: &'static str, priority: i32) -> Task {
    Task { name, middle: 15 + priority }
}

const fn high(name: &'static str) -> Task {
    Task { name, middle: HIGHEST }
}

static TASKS: [Task; 8] = [
    medium("Audio", 6),
    medium("Capture", 5),
    high("DisplayPostProcessing"),
    medium("Distribution", 4),
    high("Games"),
    medium("Playback", 3),
    high("Pro Audio"),
    medium("Window Manager", 5),
];

impl Task {
    /// The priority of its threads at AVRT_PRIORITY `relative`.
    pub fn priority(&self, relative: i32) -> i32 {
        // High tasks are 23 or more on Windows at every AVRT_PRIORITY.
        if self.middle == HIGHEST { HIGHEST } else { self.middle + relative }
    }
}

/// The task called `name`, whatever the case of its letters.
fn find(name: impl Iterator<Item = u16> + Clone) -> Option<&'static Task> {
    let small = |c: u16| if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c };
    TASKS.iter().find(|t| name.clone().map(small).eq(t.name.bytes().map(|b| small(b.into()))))
}

/// # Safety
/// `name` is a NUL-terminated string.
pub unsafe fn find_a(name: *const u8) -> Option<&'static Task> {
    // SAFETY: the caller's contract: nothing past the NUL is read.
    find((0..).map(|i| u16::from(unsafe { name.add(i).read() })).take_while(|&c| c != 0))
}

/// # Safety
/// `name` is a NUL-terminated string.
pub unsafe fn find_w(name: *const u16) -> Option<&'static Task> {
    // SAFETY: as in `find_a`.
    find((0..).map(|i| unsafe { name.add(i).read() }).take_while(|&c| c != 0))
}
