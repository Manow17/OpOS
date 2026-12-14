//! The host side of a console: what its Terminal asks for.
//!
//! The Terminal waits on its host handle (signaled when something it shows
//! changed), then takes a snapshot of the screen buffer shown: its size,
//! cursor, window, colours and the cells of the rows it draws. Keys typed
//! in its window go into the input queue; its size becomes the window's;
//! closing it sends CTRL_CLOSE_EVENT to the processes attached, and ends
//! those still there when it gives up waiting.

use super::{Console, InputRecord, bytes_of, read_struct, u32_at};
use crate::ntstatus::*;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::console as C;

impl Console {
    pub(super) fn host_ioctl(self: &Arc<Self>, code: u32, data: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
        match code {
            C::HOST_SNAPSHOT => {
                let req: C::HostRequest = read_struct(data)?;
                self.snapshot(req, out)
            }
            C::HOST_WRITE_INPUT => {
                let records: Vec<InputRecord> = data.chunks_exact(20).map(|c| c.try_into().unwrap()).collect();
                self.host_input(&records);
                Ok(0)
            }
            C::HOST_RESIZE => {
                let size: C::Coord = read_struct(data)?;
                if size.x <= 0 || size.y <= 0 {
                    return Err(INVALID_PARAMETER);
                }
                let b = self.active();
                b.screen.lock().host_resize(size.x, size.y, false).map_err(|_| NO_MEMORY)?;
                self.changed();
                Ok(0)
            }
            C::HOST_SET_WINDOW => {
                let w = data.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).ok_or(INVALID_PARAMETER)?;
                self.state.lock().window = w;
                Ok(0)
            }
            C::HOST_CLOSE => {
                if u32_at(data, 0)? == 0 {
                    self.ctrl_event(super::CTRL_CLOSE_EVENT, 0);
                } else {
                    self.end_processes();
                }
                Ok(0)
            }
            _ => Err(INVALID_HANDLE),
        }
    }

    /// The state of the screen buffer shown and the cells the request
    /// asks for: `rows` rows from `first_row` rows below the window's top
    /// (above it if negative), each `cols` cells from `first_col` columns
    /// right of the window's left edge (or buffer coordinates with
    /// HOST_ABSOLUTE), cut to the buffer and to `out`.
    fn snapshot(&self, req: C::HostRequest, out: &mut [u8]) -> Result<usize, NtStatus> {
        let head = size_of::<C::HostState>();
        if out.len() < head {
            return Err(BUFFER_TOO_SMALL);
        }
        // Cleared first: a change after this point signals it again.
        self.host_event.reset();
        let (active, switches, processes, mut flags, title_serial) = {
            let mut s = self.state.lock();
            let bell = core::mem::take(&mut s.bell);
            let flags = if bell { C::HOST_BELL } else { 0 } | if s.had_processes { C::HOST_HAD_PROCESSES } else { 0 };
            (s.active.clone(), s.switches, s.processes.len() as u32, flags, s.title_serial)
        };
        let screen = active.screen.lock();
        let i = screen.info();
        if screen.in_alternate() {
            flags |= C::HOST_ALTERNATE;
        }
        let (w, h) = i.size;
        let v = screen.host_view(req.first_row, req.rows, req.first_col, req.cols, req.flags & C::HOST_ABSOLUTE != 0, (out.len() - head) / 4);
        let state = C::HostState {
            serial: screen.serial().wrapping_add(switches << 40),
            processes,
            flags,
            size: C::Coord { x: w, y: h },
            cursor: C::Coord { x: i.cursor.0, y: i.cursor.1 },
            window: C::SmallRect { left: i.window.left, top: i.window.top, right: i.window.right, bottom: i.window.bottom },
            cursor_size: screen.cursor_size,
            cursor_visible: u32::from(screen.cursor_visible),
            attributes: i.attr,
            first_row: v.first_row,
            rows: v.rows,
            first_col: v.first_col,
            title_serial,
            colors: screen.colors,
            cols: v.cols,
            _pad: 0,
        };
        out[..head].copy_from_slice(bytes_of(&state));
        let mut at = head;
        let (x0, x1) = (v.first_col as usize, v.first_col as usize + v.cols as usize);
        for y in v.first_row..v.first_row + v.rows {
            for c in &screen.row(y)[x0..x1] {
                out[at..at + 2].copy_from_slice(&c.ch.to_le_bytes());
                out[at + 2..at + 4].copy_from_slice(&c.attr.to_le_bytes());
                at += 4;
            }
        }
        Ok(at)
    }
}
