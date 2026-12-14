//! Console output: writing text to a screen buffer, and the requests of
//! output handles (the screen buffer functions of kernel32).
//!
//! Text written with WriteFile and WriteConsoleA comes in the console's
//! output code page (a UTF-8 sequence may be split across writes);
//! WriteConsoleW's goes in as it is. What is written to the system
//! console's first buffer is also printed on the framebuffer console and
//! the serial port (in the colour of the attribute it starts with; escape
//! sequences, under virtual terminal processing, are left out).

use super::{Buffer, Console, bytes_of, put, put_u32, read_struct, units};
use crate::ntstatus::*;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_console::{Cell, Error, Rect, mode};
use opos_winabi::console as C;

/// The requests only output handles take.
pub(super) fn is_output_request(code: u32) -> bool {
    matches!(
        code,
        C::WRITE_CONSOLE_W
            | C::GET_SCREEN_BUFFER_INFO
            | C::SET_TEXT_ATTRIBUTE
            | C::SET_CURSOR_POSITION
            | C::GET_CURSOR_INFO
            | C::SET_CURSOR_INFO
            | C::FILL_OUTPUT_CHARACTER
            | C::FILL_OUTPUT_ATTRIBUTE
            | C::WRITE_OUTPUT
            | C::READ_OUTPUT
            | C::SCROLL
            | C::SET_SCREEN_BUFFER_SIZE
            | C::WRITE_OUTPUT_CELLS
            | C::READ_OUTPUT_CELLS
            | C::SET_WINDOW_INFO
            | C::GET_LARGEST_WINDOW_SIZE
            | C::GET_SCREEN_BUFFER_INFO_EX
            | C::SET_SCREEN_BUFFER_INFO_EX
            | C::SET_ACTIVE_SCREEN_BUFFER
    )
}

/// The requests only input handles take.
fn is_input_request(code: u32) -> bool {
    matches!(code, C::GET_NUMBER_OF_INPUT_EVENTS | C::FLUSH_INPUT | C::READ_INPUT | C::WRITE_INPUT | C::READ_CONSOLE_W)
}

/// The Win32 error of a screen buffer error.
fn win32(e: Error) -> u32 {
    match e {
        Error::InvalidParameter => 87,
        Error::Overflow => 534,
        Error::InvalidFunction => 1,
        Error::NoMemory => 8,
        Error::Exception => 574,
    }
}

fn status(e: Error) -> NtStatus {
    match e {
        Error::NoMemory => NO_MEMORY,
        _ => INVALID_PARAMETER,
    }
}

fn rect(r: C::SmallRect) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

fn small(r: Rect) -> C::SmallRect {
    C::SmallRect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// The length of the longest prefix of `b` that does not end inside a
/// UTF-8 sequence.
fn utf8_complete_prefix(b: &[u8]) -> usize {
    let n = b.len();
    for back in 1..=n.min(3) {
        let c = b[n - back];
        if c & 0xC0 != 0x80 {
            let need = match c {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            return if need > back { n - back } else { n };
        }
    }
    n
}

/// Prints what was written to the system console on the framebuffer
/// console (which moves to a new line on '\n' alone) and the serial port.
fn mirror(text: &[u16], mode: u32, attr: u16) {
    struct Text<'a>(&'a [u16], u32);
    impl core::fmt::Display for Text<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            use core::fmt::Write;
            let processed = self.1 & mode::PROCESSED != 0;
            let vt = self.1 & mode::VT != 0;
            // 0 text, 1 after ESC, 2 in a CSI sequence, 3 in an OSC string,
            // 4 ESC in an OSC string.
            let mut state = 0u8;
            for c in char::decode_utf16(self.0.iter().copied()) {
                let c = c.unwrap_or('\u{FFFD}');
                if vt {
                    let skip = match (state, c) {
                        (0, '\u{1B}') => {
                            state = 1;
                            true
                        }
                        (0, _) => false,
                        (1, '[') => {
                            state = 2;
                            true
                        }
                        (1, ']') => {
                            state = 3;
                            true
                        }
                        (1, ' '..='/') => true,
                        (1, _) => {
                            state = 0;
                            true
                        }
                        (2, '@'..='~') => {
                            state = 0;
                            true
                        }
                        (3, '\u{7}') => {
                            state = 0;
                            true
                        }
                        (3, '\u{1B}') => {
                            state = 4;
                            true
                        }
                        (4, _) => {
                            state = 0;
                            true
                        }
                        _ => true,
                    };
                    if skip {
                        continue;
                    }
                }
                match c {
                    '\r' | '\u{7}' if processed => {}
                    _ => f.write_char(c)?,
                }
            }
            Ok(())
        }
    }
    // The colour table holds COLORREFs (0x00BBGGRR).
    let c = opos_console::color::DEFAULT_TABLE[usize::from(attr & 0xF)];
    let rgb = ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
    crate::log::print_colored(rgb, format_args!("{}", Text(text, mode)));
}

impl Console {
    /// Writes bytes in the output code page to `b` (WriteFile,
    /// WriteConsoleA).
    pub(super) fn write_bytes(self: &Arc<Self>, b: &Arc<Buffer>, bytes: &[u8]) {
        let (cp, mut pending) = {
            let mut s = self.state.lock();
            (s.output_cp, core::mem::take(&mut s.pending))
        };
        let mut wide = Vec::new();
        if cp == opos_rtl::nls::UTF8 {
            // A UTF-8 sequence may be split across writes: keep its start.
            pending.extend_from_slice(bytes);
            let complete = utf8_complete_prefix(&pending);
            let _ = opos_rtl::nls::decode(cp, &pending[..complete], 0, |u| wide.push(u));
            let rest = pending[complete..].to_vec();
            self.state.lock().pending = rest;
        } else {
            let cp = if opos_rtl::nls::supported(cp) { cp } else { 437 };
            let _ = opos_rtl::nls::decode(cp, bytes, 0, |u| wide.push(u));
        }
        self.write_text(b, &wide);
    }

    /// Writes UTF-16 text to `b` (WriteConsoleW).
    pub fn write_text(self: &Arc<Self>, b: &Arc<Buffer>, text: &[u16]) {
        let (fx, mode, attr) = {
            let mut s = b.screen.lock();
            let (mode, attr) = (s.mode, s.attr);
            (s.write(text), mode, attr)
        };
        if self.system && Arc::ptr_eq(b, &self.main) {
            mirror(text, mode, attr);
        }
        if let Some(t) = fx.title {
            self.set_title(&t);
        }
        if !fx.reply.is_empty() {
            self.type_chars(&fx.reply);
        }
        let shown = {
            let mut s = self.state.lock();
            s.bell |= fx.bell;
            Arc::ptr_eq(&s.active, b)
        };
        if shown {
            self.changed();
        }
    }

    /// Writes UTF-16 text to the buffer shown (echoed input).
    pub(super) fn echo(self: &Arc<Self>, text: &[u16]) {
        let b = self.active();
        self.write_text(&b, text);
    }

    /// The requests of an output handle to `b` opened with `access`.
    pub(super) fn output_ioctl(self: &Arc<Self>, b: &Arc<Buffer>, access: u32, code: u32, data: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
        let need = |r: u32| if access & r == 0 { Err(ACCESS_DENIED) } else { Ok(()) };
        let (read, write) = (super::READ, super::WRITE);
        let mut changes = true;
        let r = match code {
            C::GET_MODE => {
                changes = false;
                put_u32(out, b.screen.lock().mode)
            }
            C::SET_MODE => {
                let m = super::u32_at(data, 0)?;
                if m & !mode::ALL != 0 {
                    return Err(INVALID_PARAMETER);
                }
                b.screen.lock().mode = m;
                Ok(0)
            }
            C::WRITE_CONSOLE_W => {
                need(write)?;
                let text = units(data);
                self.write_text(b, &text);
                changes = false;
                put_u32(out, text.len() as u32)
            }
            C::GET_SCREEN_BUFFER_INFO => {
                need(read)?;
                changes = false;
                let i = b.screen.lock().info();
                let info = C::ScreenBufferInfo {
                    size: C::Coord { x: i.size.0, y: i.size.1 },
                    cursor: C::Coord { x: i.cursor.0, y: i.cursor.1 },
                    attributes: i.attr,
                    window: small(i.window),
                    maximum_window_size: C::Coord { x: i.max_window.0, y: i.max_window.1 },
                };
                put(out, bytes_of(&info))
            }
            C::SET_TEXT_ATTRIBUTE => {
                need(write)?;
                let a = data.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(INVALID_PARAMETER)?;
                b.screen.lock().set_attr(a);
                changes = false;
                Ok(0)
            }
            C::SET_CURSOR_POSITION => {
                need(write)?;
                let at: C::Coord = read_struct(data)?;
                b.screen.lock().set_cursor(at.x, at.y).map_err(status)?;
                Ok(0)
            }
            C::GET_CURSOR_INFO => {
                need(read)?;
                changes = false;
                let s = b.screen.lock();
                let info = C::CursorInfo { size: s.cursor_size, visible: i32::from(s.cursor_visible) };
                drop(s);
                put(out, bytes_of(&info))
            }
            C::SET_CURSOR_INFO => {
                need(write)?;
                let info: C::CursorInfo = read_struct(data)?;
                b.screen.lock().set_cursor_info(info.size, info.visible != 0).map_err(status)?;
                Ok(0)
            }
            C::FILL_OUTPUT_CHARACTER | C::FILL_OUTPUT_ATTRIBUTE => {
                need(write)?;
                let f: C::FillRequest = read_struct(data)?;
                let n = b.screen.lock().fill((f.start.x, f.start.y), f.length, f.value, code == C::FILL_OUTPUT_ATTRIBUTE);
                put_u32(out, n)
            }
            C::WRITE_OUTPUT => {
                need(write)?;
                let req: C::OutputRegion = read_struct(data)?;
                let cells = &data[size_of::<C::OutputRegion>()..];
                self.write_output(b, req, cells, out)
            }
            C::READ_OUTPUT => {
                need(read)?;
                changes = false;
                let req: C::OutputRegion = read_struct(data)?;
                read_output(b, req, out)
            }
            C::SCROLL => {
                need(write)?;
                let s: C::ScrollRequest = read_struct(data)?;
                let clip = (s.has_clip != 0).then(|| rect(s.clip));
                b.screen.lock().scroll(rect(s.scroll), clip, (s.destination.x, s.destination.y), Cell { ch: s.fill_char, attr: s.fill_attr });
                Ok(0)
            }
            C::SET_SCREEN_BUFFER_SIZE => {
                need(write)?;
                let size: C::Coord = read_struct(data)?;
                b.screen.lock().set_size(size.x, size.y).map_err(status)?;
                Ok(0)
            }
            C::WRITE_OUTPUT_CELLS => {
                need(write)?;
                let req: C::CellsRequest = read_struct(data)?;
                let values = units(&data[size_of::<C::CellsRequest>()..]);
                let n = b.screen.lock().write_cells((req.start.x, req.start.y), &values, req.attributes != 0).map_err(status)?;
                put_u32(out, n)
            }
            C::READ_OUTPUT_CELLS => {
                need(read)?;
                changes = false;
                let req: C::CellsRequest = read_struct(data)?;
                let n = (req.length as usize).min(out.len() / 2);
                let values = b.screen.lock().read_cells((req.start.x, req.start.y), n, req.attributes != 0);
                Ok(super::put_units(out, &values))
            }
            C::SET_WINDOW_INFO => {
                need(write)?;
                let req: C::WindowRequest = read_struct(data)?;
                b.screen.lock().set_window(req.absolute != 0, rect(req.window)).map_err(status)?;
                Ok(0)
            }
            C::GET_LARGEST_WINDOW_SIZE => {
                changes = false;
                let largest = b.screen.lock().largest;
                put(out, bytes_of(&C::Coord { x: largest.0, y: largest.1 }))
            }
            C::GET_SCREEN_BUFFER_INFO_EX => {
                need(read)?;
                changes = false;
                let s = b.screen.lock();
                let i = s.info();
                let info = C::ScreenBufferInfoEx {
                    size_of: size_of::<C::ScreenBufferInfoEx>() as u32,
                    size: C::Coord { x: i.size.0, y: i.size.1 },
                    cursor: C::Coord { x: i.cursor.0, y: i.cursor.1 },
                    attributes: i.attr,
                    window: small(i.window),
                    maximum_window_size: C::Coord { x: i.max_window.0, y: i.max_window.1 },
                    popup_attributes: s.popup_attr,
                    fullscreen_supported: 0,
                    colors: s.colors,
                };
                drop(s);
                put(out, bytes_of(&info))
            }
            C::SET_SCREEN_BUFFER_INFO_EX => {
                need(write)?;
                let i: C::ScreenBufferInfoEx = read_struct(data)?;
                b.screen.lock().set_info((i.size.x, i.size.y), rect(i.window), i.attributes, i.popup_attributes, i.colors).map_err(status)?;
                Ok(0)
            }
            C::SET_ACTIVE_SCREEN_BUFFER => {
                let mut s = self.state.lock();
                if !Arc::ptr_eq(&s.active, b) {
                    s.active = b.clone();
                    s.switches += 1;
                }
                Ok(0)
            }
            _ if is_input_request(code) => Err(INVALID_HANDLE),
            _ => Err(NOT_IMPLEMENTED),
        }?;
        if changes && Arc::ptr_eq(&self.active(), b) {
            self.changed();
        }
        Ok(r)
    }

    /// WriteConsoleOutput: `cells` are the caller's block, the region cut
    /// to its array (`opos_console::cut_region`) from `coord` on, row
    /// after row.
    fn write_output(&self, b: &Arc<Buffer>, req: C::OutputRegion, cells: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
        let (array, coord) = ((req.buffer_size.x, req.buffer_size.y), (req.buffer_coord.x, req.buffer_coord.y));
        let region = rect(req.region);
        let mut s = b.screen.lock();
        let reply = match s.plan_write(region, array, coord) {
            Ok(t) => {
                let c = opos_console::cut_region(region, array, coord);
                let sent_cols = (i32::from(c.right) - i32::from(c.left) + 1).max(0) as usize;
                let at = |col: i32, row: i32| -> Cell {
                    let i = (row as usize * sent_cols + col as usize) * 4;
                    cells.get(i..i + 4).map_or(Cell { ch: 0x20, attr: 0 }, |c| Cell { ch: u16::from_le_bytes([c[0], c[1]]), attr: u16::from_le_bytes([c[2], c[3]]) })
                };
                // A region right of or below the buffer writes nothing.
                let (bw, bh) = s.size();
                if t.rect.right < bw && t.rect.bottom < bh && t.rect.left >= 0 && t.rect.top >= 0 {
                    let (w, h) = (t.rect.width() as i32, t.rect.height() as i32);
                    let (dx, dy) = (i32::from(t.at.0) - i32::from(coord.0), i32::from(t.at.1) - i32::from(coord.1));
                    let mut block = Vec::new();
                    block.try_reserve_exact((w * h) as usize).map_err(|_| NO_MEMORY)?;
                    for row in 0..h {
                        for col in 0..w {
                            block.push(at(dx + col, dy + row));
                        }
                    }
                    s.write_rect(t.rect, &block);
                }
                C::OutputReply { error: 0, rect: small(t.rect), at: C::Coord { x: t.at.0, y: t.at.1 } }
            }
            Err((e, r)) => C::OutputReply { error: win32(e), rect: small(r), at: req.buffer_coord },
        };
        drop(s);
        put(out, bytes_of(&reply))
    }
}

/// ReadConsoleOutput: the reply, then the cells of its rectangle.
fn read_output(b: &Arc<Buffer>, req: C::OutputRegion, out: &mut [u8]) -> Result<usize, NtStatus> {
    let (array, coord) = ((req.buffer_size.x, req.buffer_size.y), (req.buffer_coord.x, req.buffer_coord.y));
    let s = b.screen.lock();
    let (reply, cells) = match s.plan_read(rect(req.region), array, coord) {
        Ok(t) => (C::OutputReply { error: 0, rect: small(t.rect), at: C::Coord { x: t.at.0, y: t.at.1 } }, s.read_rect(t.rect)),
        Err((e, r)) => (C::OutputReply { error: win32(e), rect: small(r), at: req.buffer_coord }, Vec::new()),
    };
    drop(s);
    let head = size_of::<C::OutputReply>();
    if out.len() < head + cells.len() * 4 {
        return Err(BUFFER_TOO_SMALL);
    }
    out[..head].copy_from_slice(bytes_of(&reply));
    for (i, c) in cells.iter().enumerate() {
        let at = head + 4 * i;
        out[at..at + 2].copy_from_slice(&c.ch.to_le_bytes());
        out[at + 2..at + 4].copy_from_slice(&c.attr.to_le_bytes());
    }
    Ok(head + cells.len() * 4)
}
