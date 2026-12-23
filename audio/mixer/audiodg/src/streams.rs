//! The second thread: whenever the kernel's serial moves it reads the
//! streams, maps the rings of new ones, and hands the mixing thread a new
//! list; what that no longer uses is freed here.

use crate::mixing::{self, Link};
use crate::sys;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_audioclient::Control;
use opos_audioclient::nt::{self, Handle, INFINITE, Mapped};
use opos_mixer::{Entry, List, Mailbox, Shared, Voice};
use opos_winabi::audio::{MAX_STREAMS, MIXER, MixStream, RING_DATA, RUNNING, STREAMS, Streams as Header};
use opos_winabi::plain::Plain;

/// How soon to look again for lists the mixing thread gave back: two
/// periods.
const SOON_MS: u32 = 20;

/// Runs the mixer; returns only what made it impossible.
pub fn run() -> i32 {
    let e = serve();
    e.err().unwrap_or(nt::status::INVALID_DEVICE_STATE)
}

fn serve() -> Result<core::convert::Infallible, i32> {
    let control = Control::open()?;
    let link: &'static Link = Box::leak(Box::new(Link { mailbox: Mailbox::new(), kick: Handle::new_event()?, mixer: nt::open(MIXER)? }));
    // SAFETY: the thread's function, with what it expects.
    let _thread = unsafe { Handle::thread(mixing::thread, core::ptr::from_ref(link).cast_mut().cast()) }?;
    sys::set_priority(sys::MAPPING);

    let mut streams = Streams { voices: Vec::new(), answer: vec![0; size_of::<Header>() + MAX_STREAMS * size_of::<MixStream>()] };
    loop {
        let list = streams.list(&link.mixer)?;
        let serial = list.serial;
        link.mailbox.publish(list);
        link.kick.set();
        loop {
            let timeout = if link.mailbox.collect() { INFINITE } else { SOON_MS };
            if control.wait(serial, timeout)? != serial {
                break;
            }
        }
    }
}

/// The streams as last read.
struct Streams {
    /// By id. None for one whose ring could not be mapped: its section is
    /// closed, and it stays silent.
    voices: Vec<(u32, Option<Arc<Voice>>)>,
    /// STREAMS's answer, its memory kept.
    answer: Vec<u8>,
}

impl Streams {
    fn list(&mut self, mixer: &Handle) -> Result<Box<List>, i32> {
        let given = nt::control(mixer, STREAMS, &[], &mut self.answer)?;
        let (head, records) = self.answer[..given].split_at_checked(size_of::<Header>()).ok_or(nt::status::INVALID_PARAMETER)?;
        let head = Header::from_bytes(head).ok_or(nt::status::INVALID_PARAMETER)?;
        let mut voices = Vec::new();
        let mut entries = Vec::new();
        for s in records.chunks_exact(size_of::<MixStream>()).filter_map(MixStream::from_bytes) {
            let known = self.voices.iter().find(|v| v.0 == s.id).map(|v| v.1.clone());
            let voice = known.unwrap_or_else(|| map(&s).map(Arc::new));
            voices.push((s.id, voice.clone()));
            let Some(voice) = voice else { continue };
            entries.push(Entry { voice, id: s.id, epoch: s.epoch, running: s.state == RUNNING, volume: s.volume, session: s.session });
        }
        self.voices = voices;
        Ok(List::new(head.serial, head.master, head.output, entries))
    }
}

/// Maps a stream's ring. The section is unmapped and closed with the voice,
/// or here if there will be none.
fn map(s: &MixStream) -> Option<Voice> {
    let section = Mapped::new(s.section).inspect_err(|e| opos_dllrt::log(format_args!("audiodg: no view of a ring: {e:#010x}"))).ok()?;
    let ring = s.format.ring as usize * opos_mixer::voice::frame_of(&s.format)?;
    if section.bytes < RING_DATA + ring {
        return None;
    }
    // SAFETY: a view of at least that many bytes, there until dropped.
    let shared = unsafe { Shared::new(section.base, ring, Box::new(section)) };
    Voice::new(&s.format, shared, s.played, s.starved)
}
