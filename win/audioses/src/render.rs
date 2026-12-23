//! IAudioRenderClient, and what a program's samples go through.
//!
//! GetBuffer gives out one piece of memory, always the same, and
//! ReleaseBuffer copies it into the ring: a program writes across the ring's
//! end in one go, and may expect the alignment Windows gives (a page) even
//! after an odd number of frames.
//!
//! Measured on Windows 11 (`wasbuf.c`): the order of the checks, that a
//! buffer refused by ReleaseBuffer stays held, and that one of 0 frames is
//! not held at all.

use crate::adjust::Adjust;
use crate::client::Shared;
use crate::format::Format;
use crate::hr;
use crate::object::{destroy, face, new, of};
use crate::os::{Lock, Pages};
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use opos_audioclient::Stream;
use opos_com::{E_INVALIDARG, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};

pub const IID_RENDER: Guid = guid("F294ACFC-3146-4483-A7BF-ADDCA7C260E2");

const SILENT: u32 = 2; // AUDCLNT_BUFFERFLAGS_*

/// Copies `bytes`, `frames` frames, into the ring, where there is room.
pub fn put(stream: &Stream, frames: u32, bytes: &[u8]) {
    let (a, b) = stream.space(frames);
    // SAFETY: the room is ours until `commit`: the lock around `State` lets
    // one thread at a time write.
    let (a, b) = unsafe { (&mut *a, &mut *b) };
    let (first, second) = bytes.split_at(a.len().min(bytes.len()));
    a[..first.len()].copy_from_slice(first);
    let rest = second.len().min(b.len());
    b[..rest].copy_from_slice(&second[..rest]);
    stream.commit(frames);
}

/// The program's side of a stream that plays.
pub struct Filling {
    /// What GetBuffer gives out: `size` frames.
    memory: Pages,
    format: Format,
    size: u32,
    state: Lock<State>,
}

struct State {
    /// Frames the program was given and has not released.
    held: u32,
    /// Frames written since the last reset.
    written: u64,
    adjust: Option<Adjust>,
}

impl Filling {
    pub fn new(format: Format, size: u32, adjustable: bool) -> Option<Filling> {
        let memory = Pages::new(size as usize * format.block as usize)?;
        let adjust = adjustable.then(|| Adjust::new(format.channels as usize, format.rate));
        Some(Filling { memory, format, size, state: Lock::new(State { held: 0, written: 0, adjust }) })
    }

    fn get(&self, stream: &Stream, frames: u32) -> Result<*mut u8, i32> {
        let mut s = self.state.lock();
        if s.held != 0 {
            return Err(hr::OUT_OF_ORDER);
        }
        if frames > self.size - s.padding(stream, self.size) {
            return Err(hr::BUFFER_TOO_LARGE);
        }
        s.held = frames;
        Ok(if frames == 0 { null_mut() } else { self.memory.start() })
    }

    fn release(&self, stream: &Stream, frames: u32, flags: u32) -> i32 {
        let mut s = self.state.lock();
        if s.held == 0 {
            return if frames == 0 { S_OK } else { hr::OUT_OF_ORDER };
        }
        if flags & !SILENT != 0 {
            return E_INVALIDARG;
        }
        if frames > s.held {
            return hr::INVALID_SIZE;
        }
        if frames != 0 {
            // SAFETY: inside the memory, which has `size` frames; the
            // program has given them back.
            let bytes = unsafe { core::slice::from_raw_parts_mut(self.memory.start(), frames as usize * self.format.block as usize) };
            if flags & SILENT != 0 {
                bytes.fill(self.format.silence());
            }
            match &mut s.adjust {
                Some(a) => a.write(stream, self.format.sample, bytes),
                None => put(stream, frames, bytes),
            }
            s.written += u64::from(frames);
        }
        s.held = 0;
        S_OK
    }

    /// Frames written that the mixer has not taken.
    pub fn padding(&self, stream: &Stream) -> u32 {
        self.state.lock().padding(stream, self.size)
    }

    /// Frames the mixer has taken since the last reset.
    pub fn taken(&self, stream: &Stream) -> u64 {
        let s = self.state.lock();
        s.written - u64::from(s.padding(stream, self.size))
    }

    /// The program's frames that `ring` frames of the ring stand for.
    pub fn program(&self, ring: u64) -> u64 {
        self.state.lock().adjust.as_ref().map_or(ring, |a| a.program(ring))
    }

    pub fn set_rate(&self, rate: f32) {
        if let Some(a) = &mut self.state.lock().adjust {
            a.set_rate(rate);
        }
    }

    /// Empties the stopped stream, unless the program holds a buffer.
    pub fn reset(&self, stream: &Stream) -> Result<(), i32> {
        let mut s = self.state.lock();
        if s.held != 0 {
            return Err(hr::BUFFER_OPERATION_PENDING);
        }
        stream.reset().map_err(crate::hresult)?;
        s.written = 0;
        if let Some(a) = &mut s.adjust {
            a.reset();
        }
        Ok(())
    }
}

impl State {
    fn padding(&self, stream: &Stream, size: u32) -> u32 {
        match &self.adjust {
            Some(a) => (self.written - a.taken(stream)).min(u64::from(size)) as u32,
            None => stream.padding(),
        }
    }
}

// -------------------------------------------------------- the object ----

#[repr(C)]
struct Render {
    head: Head,
    face: Face<Table>,
    client: Shared,
}

#[repr(C)]
struct Table {
    base: Unknown,
    get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
}

static TABLE: Table = Table { base: UNKNOWN, get_buffer, release_buffer };
static KIND: Kind = Kind {
    faces: &[(IID_RENDER, offset_of!(Render, face)), (crate::client::IID_AGILE, offset_of!(Render, face))],
    destroy: destroy::<Render>,
};

/// A client's IAudioRenderClient, with one reference.
pub fn service(client: Shared) -> *mut Head {
    new(|head| Render { head: crate::object::head(&KIND), face: face(&TABLE, head), client }) as *mut Head
}

unsafe extern "system" fn get_buffer(this: *mut c_void, frames: u32, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a render client's face, by COM's rules; `out` is checked.
    unsafe {
        out.write(null_mut());
        let client = &of::<Render>(this).client;
        match client.filling().and_then(|f| f.get(client.stream(), frames)) {
            Ok(p) => out.write(p),
            Err(e) => return e,
        }
    }
    S_OK
}

unsafe extern "system" fn release_buffer(this: *mut c_void, frames: u32, flags: u32) -> i32 {
    // SAFETY: a render client's face, by COM's rules.
    let client = unsafe { &of::<Render>(this).client };
    match client.filling() {
        Ok(f) => f.release(client.stream(), frames, flags),
        Err(e) => e,
    }
}
