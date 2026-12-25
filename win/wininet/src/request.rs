//! Making a request and taking its steps: send, or begin, write and end;
//! then read.
//!
//! Measured with `wisync.c`: reading what was not sent is the end of a body
//! (TRUE, no bytes), reading after a failure ERROR_INTERNET_INCORRECT_
//! HANDLE_STATE; writing out of turn is the latter as well, ending out of
//! turn ERROR_INTERNET_OPERATION_CANCELLED. A request can be sent again.

use crate::message::{SECURE, bring, change};
use crate::object::*;
use crate::queue;
use crate::session::hand_out;
use crate::steps::{self, Buffer, Run, Step};
use crate::sys::answer;
use crate::text::{self, units, wire};
use crate::whole::undotted;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_shelltext::both;
use opos_webclient::ask::Ask;
use opos_webclient::errors::*;
use opos_webclient::fields::{ADD, COALESCE_WITH_COMMA, Fields, REPLACE, one_line};
use opos_webclient::lock::Lock;
use opos_webclient::queue::Queue;
use opos_webclient::talk::Server;
use opos_webclient::wire::Cancel;

/// IRF_NO_WAIT.
const NO_WAIT: u32 = 8;

/// INTERNET_BUFFERSA and W.
#[repr(C)]
pub struct Buffers<C> {
    size: u32,
    next: usize,
    header: *const C,
    header_len: u32,
    header_total: u32,
    buffer: *mut u8,
    len: u32,
    total: u32,
    offset: [u32; 2],
}

impl<C> Buffers<C> {
    /// # Safety
    /// `p` is null or points to such a structure.
    unsafe fn at<'a>(p: *mut Buffers<C>) -> Result<Option<&'a mut Buffers<C>>, u32> {
        // SAFETY: the caller's word.
        match unsafe { p.as_mut() } {
            Some(b) if b.size as usize != size_of::<Buffers<C>>() => Err(INVALID_PARAMETER),
            other => Ok(other),
        }
    }
}

/// The path and the query as they are sent (measured): without control
/// characters, spaces as `%20`, a path with `/` for `\` and without dots;
/// all else as it is.
pub fn target(text: &str) -> String {
    let text: String = text.chars().filter(|&c| c >= ' ' && c != '\x7F').collect();
    let (path, rest) = text.split_at(text.find(['?', '#']).unwrap_or(text.len()));
    let path = path.replace('\\', "/");
    let path = if path.starts_with('/') { path } else { format!("/{path}") };
    (undotted(&path, false) + rest).replace(' ', "%20")
}

/// What to ask a server for, without a body. The version makes no
/// difference: WinINet sends HTTP/1.1 even if asked for 1.0 (measured).
pub fn ask(to: Server, secure: bool, verb: &str, target: String, fields: Fields) -> Ask {
    Ask { secure, to, verb: verb.into(), version: "HTTP/1.1".into(), target, fields, body: Vec::new(), length: 0, login: None }
}

/// Makes a request of a connection's.
pub fn make(connection: Arc<Object>, ask: Ask, flags: u32, context: usize) -> Result<Arc<Object>, u32> {
    let request = Request {
        flags,
        ask: Lock::new(ask),
        counted: AtomicBool::new(false),
        again: AtomicBool::new(false),
        stage: Lock::new(Stage::New),
        head: Lock::new(None),
        run: Lock::new(Run::new()),
        cancel: Cancel::new()?,
        queue: Queue::new(),
    };
    let settings = connection.settings.lock().clone();
    Object::make(Some(connection), Kind::Request(Box::new(request)), settings, context)
}

/// Only the flag makes a request one for HTTPS: port 443 without it is asked
/// in plain text, as Windows does (measured with a listener there). The
/// referrer and the types end where their line would (wiclose.c).
///
/// # Safety
/// The strings are null or NUL-terminated; `types` is null or a list of
/// strings that ends with a null.
unsafe fn open_request<C: text::Kind>(
    connection: usize,
    verb: *const C,
    path: *const C,
    _version: *const C,
    referer: *const C,
    types: *const *const C,
    flags: u32,
    context: usize,
) -> usize {
    hand_out((|| {
        let connection = get(connection)?;
        let Kind::Connection(Connection { server, .. }) = &connection.kind else { return Err(INCORRECT_HANDLE_TYPE) };
        let server = server.clone();
        // SAFETY: the caller's word, for all of these.
        let (verb, path, referer) = unsafe { (wire(verb, u32::MAX), wire(path, u32::MAX), one_line(&wire(referer, u32::MAX))) };
        let verb = if verb.is_empty() { "GET" } else { &verb };
        if !verb.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(INVALID_PARAMETER);
        }
        let mut fields = Fields::new();
        if !referer.is_empty() {
            change(&mut fields, &format!("Referer: {referer}"), ADD)?;
        }
        for i in 0.. {
            // SAFETY: the list goes on until its null.
            let kind = if types.is_null() { core::ptr::null() } else { unsafe { types.add(i).read() } };
            if kind.is_null() {
                break;
            }
            // SAFETY: a string of the list.
            let kind = one_line(&unsafe { wire(kind, u32::MAX) });
            if !kind.is_empty() {
                change(&mut fields, &format!("Accept: {kind}"), ADD | COALESCE_WITH_COMMA)?;
            }
        }
        make(connection, ask(server, flags & SECURE != 0, verb, target(&path), fields), flags, context)
    })())
}

/// # Safety
/// `text` is null or as long as `len` says.
unsafe fn add_headers<C: text::Kind>(handle: usize, text: *const C, len: u32, how: u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        // SAFETY: the caller's word.
        let text = unsafe { wire(text, len) };
        let mut ask = object.as_request()?.ask.lock();
        change(&mut ask.fields, &text, how)
    })())
}

/// Readies a request to be sent, with more fields and (the beginning of) its
/// body.
pub fn prepare(request: &Request, more: &str, body: Vec<u8>, total: u64) -> Result<(), u32> {
    if *request.stage.lock() == Stage::Busy {
        return Err(INCORRECT_HANDLE_STATE);
    }
    {
        let mut ask = request.ask.lock();
        bring(&mut ask.fields, more)?;
        ask.length = total.max(body.len() as u64);
        ask.body = body;
        if request.counted.load(Ordering::Relaxed) && ask.fields.get("Content-Length").is_some() {
            let length = format!("Content-Length: {}", ask.length);
            ask.fields.change(&length, REPLACE)?;
        }
    }
    *request.stage.lock() = Stage::Busy;
    Ok(())
}

/// # Safety
/// The strings and buffers are null or as long as their lengths say.
unsafe fn send_request<C: text::Kind>(handle: usize, headers: *const C, headers_len: u32, body: *const u8, len: u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        // SAFETY: the caller's word.
        let (more, body) = unsafe { (wire(headers, headers_len), units(body, if len == u32::MAX { 0 } else { len }).to_vec()) };
        prepare(object.as_request()?, &more, body, 0)?;
        queue::take(&object, Step::Send)
    })())
}

/// # Safety
/// `with` is null or an INTERNET_BUFFERS of strings and buffers as long as
/// it says.
unsafe fn send_request_ex<C: text::Kind>(handle: usize, with: *mut Buffers<C>, _out: usize, _flags: u32, context: usize) -> i32 {
    answer((|| {
        let object = request(handle)?;
        // SAFETY: the caller's word, here and below.
        let with = unsafe { Buffers::at(with) }?;
        // SAFETY: the same.
        let given = |b: &mut Buffers<C>| unsafe { (wire(b.header, b.header_len), units(b.buffer.cast_const(), b.len).to_vec(), u64::from(b.total)) };
        let (more, body, total) = with.map_or_else(Default::default, given);
        prepare(object.as_request()?, &more, body, total)?;
        if context != 0 {
            object.context.store(context, Ordering::Relaxed);
        }
        queue::take(&object, Step::Begin)
    })())
}

/// # Safety
/// `out` is only compared with null.
unsafe fn end_request<C: text::Kind>(handle: usize, out: *const Buffers<C>, _flags: u32, _context: usize) -> i32 {
    answer((|| {
        let object = request(handle)?;
        if !out.is_null() {
            return Err(INVALID_PARAMETER);
        }
        {
            let mut stage = object.as_request()?.stage.lock();
            if !matches!(*stage, Stage::Sent { .. }) {
                return Err(OPERATION_CANCELLED);
            }
            *stage = Stage::Busy;
        }
        queue::take(&object, Step::End)
    })())
}

/// Reads until the buffer is full or the body at its end; or only what is
/// there.
fn read(handle: usize, buffer: Buffer) -> Result<(), u32> {
    let object = request(handle)?;
    if buffer.at == 0 && buffer.len > 0 || buffer.got == 0 {
        return Err(INVALID_PARAMETER);
    }
    let stage = *object.as_request()?.stage.lock();
    if stage == Stage::Failed {
        return Err(INCORRECT_HANDLE_STATE);
    }
    if buffer.len == 0 || matches!(stage, Stage::New | Stage::Sent { .. }) {
        // SAFETY: the program's DWORD.
        unsafe { (buffer.got as *mut u32).write_unaligned(0) };
        return Ok(());
    }
    queue::take(&object, Step::Read(buffer))
}

/// # Safety
/// `with` is null or an INTERNET_BUFFERS; it and its buffer stay until the
/// callback has been told in an asynchronous session.
unsafe fn read_file_ex<C: text::Kind>(handle: usize, with: *mut Buffers<C>, flags: u32, _context: usize) -> i32 {
    answer((|| {
        // SAFETY: the caller's word.
        let b = unsafe { Buffers::at(with) }?.ok_or(INVALID_PARAMETER)?;
        let got = &raw mut b.len as usize;
        read(handle, Buffer { at: b.buffer as usize, len: b.len as usize, got, partly: flags & NO_WAIT != 0 })
    })())
}

both! {
    HttpOpenRequestA HttpOpenRequestW = open_request(
        connection: usize, verb: *const C, path: *const C, version: *const C, referer: *const C,
        types: *const *const C, flags: u32, context: usize
    ) -> usize;
    HttpAddRequestHeadersA HttpAddRequestHeadersW = add_headers(handle: usize, text: *const C, len: u32, how: u32) -> i32;
    HttpSendRequestA HttpSendRequestW = send_request(handle: usize, headers: *const C, headers_len: u32, body: *const u8, len: u32) -> i32;
    HttpSendRequestExA HttpSendRequestExW = send_request_ex(handle: usize, with: *mut Buffers<C>, out: usize, flags: u32, context: usize) -> i32;
    HttpEndRequestA HttpEndRequestW = end_request(handle: usize, out: *const Buffers<C>, flags: u32, context: usize) -> i32;
    InternetReadFileExA InternetReadFileExW = read_file_ex(handle: usize, with: *mut Buffers<C>, flags: u32, context: usize) -> i32;
}

/// # Safety
/// `buffer` has room for `len` bytes; both pointers stay until the callback
/// has been told in an asynchronous session.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetReadFile(handle: usize, buffer: *mut u8, len: u32, got: *mut u32) -> i32 {
    answer(read(handle, Buffer { at: buffer as usize, len: len as usize, got: got as usize, partly: false }))
}

/// # Safety
/// `available` is null or writable, and stays so until the callback has been
/// told in an asynchronous session.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetQueryDataAvailable(handle: usize, available: *mut u32, _flags: u32, _context: usize) -> i32 {
    answer((|| {
        let object = request(handle)?;
        if available.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let stage = *object.as_request()?.stage.lock();
        match stage {
            Stage::Failed => Err(INCORRECT_HANDLE_STATE),
            Stage::New | Stage::Sent { .. } => {
                // SAFETY: the caller's word.
                unsafe { available.write(0) };
                Ok(())
            }
            _ => queue::take(&object, Step::Available(available as usize)),
        }
    })())
}

/// More than was announced is refused: it would be the beginning of another
/// request.
///
/// # Safety
/// `data` is `len` long, `written` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetWriteFile(handle: usize, data: *const u8, len: u32, written: *mut u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        {
            let mut stage = object.as_request()?.stage.lock();
            let Stage::Sent { left } = &mut *stage else { return Err(INCORRECT_HANDLE_STATE) };
            if data.is_null() && len > 0 || written.is_null() || u64::from(len) > *left {
                return Err(INVALID_PARAMETER);
            }
            if *left != u64::MAX {
                *left -= u64::from(len);
            }
        }
        // SAFETY: the caller's word, for both.
        unsafe {
            let data = if len == 0 { &[] } else { core::slice::from_raw_parts(data, len as usize) };
            steps::write(&object, data)?;
            written.write(len);
        }
        Ok(())
    })())
}
