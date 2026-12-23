//! The kernel's side of a stream and of the volumes: `\Device\Audio\Stream`
//! and `\Device\Audio\Control` (`opos_winabi::audio`). The kernel checks
//! every value, so nothing is checked twice here.

use crate::nt::{self, Handle, Mapped, status};
use crate::ring::View;
use crate::{ControlSide, StreamSide, is_loopback};
use opos_winabi::audio as abi;
use opos_winabi::audio::{Level, Levels, MAX_CHANNELS, Outputs, RING_DATA, Session, SessionLevel, SessionName, StreamFormat, StreamInfo, StreamOpened, WaitChange};
use opos_winabi::plain::Plain;

/// An open `\Device\Audio\Stream`. The fields are dropped in this order:
/// closing the handle ends the stream, then its ring goes.
pub struct Stream {
    handle: Handle,
    view: View,
    _section: Mapped,
}

impl Stream {
    pub fn open(format: &StreamFormat) -> Result<Stream, i32> {
        let handle = nt::open(abi::STREAM)?;
        let opened: StreamOpened = nt::ask(&handle, abi::FORMAT, format.as_bytes())?;
        let section = Mapped::new(opened.section)?;
        let frame = opened.frame as usize;
        if format.ring == 0 || section.bytes < RING_DATA + format.ring as usize * frame {
            return Err(status::INVALID_PARAMETER); // not what was asked for
        }
        // SAFETY: the view is as long as that, page-aligned, and kept as
        // long as the `Stream`.
        let view = unsafe { View::new(section.base, format.ring, frame, is_loopback(format)) };
        Ok(Stream { handle, view, _section: section })
    }
}

impl StreamSide for Stream {
    fn view(&self) -> &View {
        &self.view
    }

    fn set_event(&self, event: usize) -> Result<(), i32> {
        nt::tell(&self.handle, abi::EVENT, (event as u64).as_bytes())
    }

    fn start(&self) -> Result<(), i32> {
        nt::tell(&self.handle, abi::START, &[])
    }

    fn stop(&self) -> Result<(), i32> {
        nt::tell(&self.handle, abi::STOP, &[])
    }

    fn reset(&self) -> Result<(), i32> {
        nt::tell(&self.handle, abi::RESET, &[])
    }

    fn set_volume(&self, channels: &[f32; MAX_CHANNELS]) -> Result<(), i32> {
        nt::tell(&self.handle, abi::VOLUME, channels.as_bytes())
    }

    fn info(&self) -> Result<StreamInfo, i32> {
        nt::ask(&self.handle, abi::INFO, &[])
    }
}

/// An open `\Device\Audio\Control`.
pub struct Control(Handle);

impl Control {
    pub fn open() -> Result<Control, i32> {
        nt::open(abi::CONTROL).map(Control)
    }
}

impl ControlSide for Control {
    fn outputs(&self) -> Result<Outputs, i32> {
        nt::ask(&self.0, abi::OUTPUTS, &[])
    }

    fn levels(&self, sessions: &mut [Session]) -> Result<Levels, i32> {
        const RECORD: usize = size_of::<Session>();
        let mut answer = alloc::vec![0; size_of::<Levels>() + RECORD * sessions.len()];
        let given = nt::control(&self.0, abi::LEVELS, &[], &mut answer)?;
        let (head, records) = answer[..given].split_at_checked(size_of::<Levels>()).ok_or(status::INVALID_PARAMETER)?;
        let levels = Levels::from_bytes(head).ok_or(status::INVALID_PARAMETER)?; // as long as it is
        for (to, from) in sessions.iter_mut().zip(records.chunks_exact(RECORD)) {
            *to = Session::from_bytes(from).unwrap_or(*to);
        }
        Ok(levels)
    }

    fn set_master(&self, level: Level) -> Result<(), i32> {
        nt::tell(&self.0, abi::SET_MASTER, level.as_bytes())
    }

    fn set_session(&self, id: [u8; 16], process: u32, level: Level) -> Result<(), i32> {
        nt::tell(&self.0, abi::SET_SESSION, SessionLevel { id, process, reserved: 0, level }.as_bytes())
    }

    fn name_session(&self, id: [u8; 16], name: &[u16; 64]) -> Result<(), i32> {
        nt::tell(&self.0, abi::NAME_SESSION, SessionName { id, name: *name }.as_bytes())
    }

    fn set_output(&self, id: u32) -> Result<(), i32> {
        nt::tell(&self.0, abi::SET_OUTPUT, id.as_bytes())
    }

    fn wait(&self, serial: u32, timeout_ms: u32) -> Result<u32, i32> {
        nt::ask(&self.0, abi::WAIT_CHANGE, WaitChange { serial, timeout: timeout_ms }.as_bytes())
    }

    fn cancel(&self) {
        let _ = nt::tell(&self.0, abi::CANCEL, &[]);
    }
}
