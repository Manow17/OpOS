//! One USB device the harness plays: a [`Model`] says what the device is
//! and what its reports look like; [`Device`] answers QEMU for it on a
//! thread of its own and does what the injection specs ask, faults
//! included.

use super::State;
use super::redir::{self, Packet as Redir, Setup, Status};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// How long the harness waits for QEMU, or for what a question asks about.
const WAIT: Duration = Duration::from_secs(20);

/// A packet for an interrupt IN endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub endpoint: u8,
    pub data: Vec<u8>,
}

/// What a device says about itself.
pub struct Describe {
    pub device: [u8; 18],
    /// The whole configuration descriptor (interfaces, HID, endpoints).
    pub configuration: Vec<u8>,
    /// Strings 1, 2, ... in US English.
    pub strings: Vec<&'static str>,
    /// The HID report descriptor of its first interface, if it has one.
    pub report: Vec<u8>,
}

/// A kind of USB device. Every method runs with the device locked: none
/// may block.
pub trait Model: Send {
    fn describe(&self) -> Describe;

    /// The packets that tell the host `state`.
    fn report(&mut self, state: &State) -> Vec<Packet>;

    /// The host sent `data` to OUT endpoint `endpoint` (0: a HID SET_REPORT
    /// on the control pipe); returns what the device sends back.
    fn output(&mut self, _endpoint: u8, _data: &[u8]) -> Vec<Packet> {
        Vec::new()
    }

    /// The host began to poll IN endpoint `endpoint` (once after the device
    /// was plugged in or reset); returns what the device says then.
    fn polled(&mut self, _endpoint: u8) -> Vec<Packet> {
        Vec::new()
    }

    /// A control request the harness does not answer itself (it does the
    /// standard ones and HID's): the data for the host, empty for a
    /// request without any; None stalls it.
    fn control(&mut self, _setup: &Setup, _data: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// What the motors do now: the low and the high frequency one, 0 to
    /// 65535. None for a device without motors.
    fn rumble(&self) -> Option<(u16, u16)> {
        None
    }
}

/// How a kind of transfer goes wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fault {
    #[default]
    None,
    /// The next n are stalled.
    Stall(u32),
    /// None is answered until the fault is taken back.
    Hang,
}

/// What an IN endpoint does next.
enum Next {
    Report(Vec<u8>),
    /// It halts, until the host clears it.
    Stall,
    /// A transaction fails once.
    Fail,
}

/// A transfer or control request that has no answer yet.
struct Held {
    kind: u32,
    id: u64,
    body: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    stream: Option<TcpStream>,
    /// QEMU said hello.
    ready: bool,
    wide: bool,
    /// Why the connection ended.
    broken: Option<String>,
    model: Option<Box<dyn Model>>,
    /// QEMU still has to acknowledge a disconnect.
    leaving: bool,
    state: State,
    /// IN endpoints (bit n: endpoint n) the host has polled, and halted.
    polled: u16,
    halted: u16,
    /// What the IN endpoints have for the host, in order, and its requests
    /// for it.
    queue: VecDeque<(u8, Next)>,
    requests: Vec<Held>,
    out_fault: Fault,
    control_fault: Fault,
    /// OUT packets and control requests left hanging.
    held: Vec<Held>,
    /// Every packet the host sent since the device was plugged in.
    outs: Vec<(u8, Vec<u8>)>,
    /// CLEAR_FEATURE(ENDPOINT_HALT) requests since then.
    halts_cleared: u32,
    /// Reports the host took over the whole run.
    reports: u64,
}

struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
}

pub struct Device {
    pub port: u16,
    shared: Arc<Shared>,
}

impl Device {
    /// Waits on 127.0.0.1 (never the wildcard address: the host's firewall
    /// would ask about it) for QEMU's connection.
    pub fn listen() -> Result<Device, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("USB peer: listening: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let shared = Arc::new(Shared { inner: Mutex::default(), changed: Condvar::new() });
        let s = shared.clone();
        thread::spawn(move || {
            let why = serve(&listener, &s).err().map_or_else(|| "closed".into(), |e| e.to_string());
            let mut i = lock(&s);
            i.broken = Some(why);
            i.stream = None;
            s.changed.notify_all();
        });
        Ok(Device { port, shared })
    }

    /// Waits until `done` gives something, or the connection breaks, or
    /// `limit` passes.
    fn wait<T>(&self, limit: Duration, mut done: impl FnMut(&mut Inner) -> Option<T>) -> Result<Option<T>, String> {
        let end = Instant::now() + limit;
        let mut i = lock(&self.shared);
        loop {
            if let Some(t) = done(&mut i) {
                return Ok(Some(t));
            }
            if let Some(why) = &i.broken {
                return Err(format!("the connection to QEMU ended: {why}"));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            i = self.shared.changed.wait_timeout(i, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub fn plug(&self, model: Box<dyn Model>) -> Result<(), String> {
        let ready = |i: &mut Inner| (i.ready && !i.leaving).then_some(());
        self.wait(WAIT, ready)?.ok_or("QEMU is not ready for the device")?;
        let mut i = lock(&self.shared);
        if i.model.is_some() {
            return Err("it is plugged in already".into());
        }
        let d = model.describe();
        i.model = Some(model);
        i.state = State::default();
        i.outs.clear();
        i.halts_cleared = 0;
        i.out_fault = Fault::None;
        i.control_fault = Fault::None;
        i.reset();
        let (interfaces, endpoints) = lists(&d.configuration);
        i.send(redir::INTERFACE_INFO, 0, &interfaces)?;
        i.send(redir::EP_INFO, 0, &endpoints)?;
        let mut connect = vec![redir::FULL_SPEED];
        connect.extend(&d.device[4..7]); // class, subclass, protocol
        connect.extend(&d.device[8..14]); // vendor, product, version
        i.send(redir::DEVICE_CONNECT, 0, &connect)
    }

    pub fn unplug(&self) -> Result<(), String> {
        let mut i = lock(&self.shared);
        if i.model.take().is_none() {
            return Err("it is not plugged in".into());
        }
        i.reset();
        i.leaving = true;
        i.send(redir::DEVICE_DISCONNECT, 0, &[])
    }

    /// Changes the controls and sends the report that says so.
    pub fn update(&self, change: impl FnOnce(&mut State)) -> Result<(), String> {
        let mut i = lock(&self.shared);
        change(&mut i.state);
        let state = i.state;
        let packets = i.model.as_mut().ok_or("it is not plugged in")?.report(&state);
        i.send_all(packets)
    }

    /// Sends `count` reports at once, the left stick at 1, 2, ... and
    /// the last one with the controls as they are.
    pub fn burst(&self, count: u32) -> Result<(), String> {
        let mut i = lock(&self.shared);
        let state = i.state;
        for n in 1..=count {
            let s = if n == count { state } else { State { left_x: (n % 32768) as i16, ..state } };
            let packets = i.model.as_mut().ok_or("it is not plugged in")?.report(&s);
            i.send_all(packets)?;
        }
        Ok(())
    }

    /// Sends exactly `data` on the first interrupt IN endpoint.
    pub fn raw(&self, data: Vec<u8>) -> Result<(), String> {
        let mut i = lock(&self.shared);
        let endpoint = i.first_in()?;
        i.send_all(vec![Packet { endpoint, data }])
    }

    /// Halts the first interrupt IN endpoint after the reports it still
    /// has, until the host clears it.
    pub fn stall_in(&self) -> Result<(), String> {
        self.next(Next::Stall)
    }

    /// One failed transaction there.
    pub fn fail_in(&self) -> Result<(), String> {
        self.next(Next::Fail)
    }

    fn next(&self, what: Next) -> Result<(), String> {
        let mut i = lock(&self.shared);
        let endpoint = i.first_in()?;
        i.queue.push_back((endpoint, what));
        i.serve()
    }

    /// Stalls the next `n` packets to OUT endpoints, or control requests.
    pub fn stall(&self, control: bool, n: u32) {
        *lock(&self.shared).fault(control) = Fault::Stall(n);
    }

    /// Leaves them without an answer, until [`resume`](Self::resume).
    pub fn hang(&self, control: bool) {
        *lock(&self.shared).fault(control) = Fault::Hang;
    }

    /// Takes the fault back and answers what was left waiting.
    pub fn resume(&self, control: bool) -> Result<(), String> {
        let mut i = lock(&self.shared);
        *i.fault(control) = Fault::None;
        for h in std::mem::take(&mut i.held) {
            i.transfer(h.kind, h.id, h.body)?;
        }
        self.shared.changed.notify_all();
        Ok(())
    }

    /// The `n`th packet (from 0) the host sent since the device was plugged
    /// in, with its endpoint; None if it does not come.
    pub fn out(&self, n: usize) -> Result<Option<(u8, Vec<u8>)>, String> {
        self.wait(WAIT, |i| i.outs.get(n).cloned())
    }

    pub fn outs(&self) -> usize {
        lock(&self.shared).outs.len()
    }

    /// Waits until the motors do `want`; returns what they do.
    pub fn rumble(&self, want: Option<(u16, u16)>) -> Result<Option<(u16, u16)>, String> {
        let now = |i: &Inner| i.model.as_ref().and_then(|m| m.rumble());
        if want.is_some() {
            self.wait(WAIT, |i| (now(i) == want).then_some(()))?;
        }
        Ok(now(&lock(&self.shared)))
    }

    /// Waits until the host polls an IN endpoint.
    pub fn polled(&self) -> Result<bool, String> {
        Ok(self.wait(WAIT, |i| (i.polled != 0).then_some(()))?.is_some())
    }

    /// CLEAR_FEATURE(ENDPOINT_HALT) requests since it was plugged in.
    pub fn halts_cleared(&self) -> u32 {
        lock(&self.shared).halts_cleared
    }

    /// Reports the host took over the whole run.
    pub fn reports(&self) -> u64 {
        lock(&self.shared).reports
    }
}

fn lock(s: &Shared) -> MutexGuard<'_, Inner> {
    s.inner.lock().unwrap_or_else(|e| e.into_inner())
}

/// Talks to QEMU until the connection ends.
fn serve(listener: &TcpListener, s: &Shared) -> std::io::Result<()> {
    let (mut stream, _) = listener.accept()?;
    stream.set_nodelay(true)?;
    redir::write(&mut stream, false, redir::HELLO, 0, &redir::hello())?;
    lock(s).stream = Some(stream.try_clone()?);
    let mut wide = false;
    loop {
        let p = redir::read(&mut stream, wide)?;
        let mut i = lock(s);
        if p.kind == redir::HELLO {
            wide = redir::capabilities(&p.body) & redir::CAP_64BIT_IDS != 0;
            i.wide = wide;
            i.ready = true;
        } else {
            i.handle(p).map_err(|e| std::io::Error::new(ErrorKind::Other, e))?;
        }
        s.changed.notify_all();
    }
}

impl Inner {
    fn send(&mut self, kind: u32, id: u64, body: &[u8]) -> Result<(), String> {
        let wide = self.wide;
        let stream = self.stream.as_mut().ok_or("QEMU is not connected")?;
        redir::write(stream, wide, kind, id, body).map_err(|e| format!("writing to QEMU: {e}"))
    }

    fn fault(&mut self, control: bool) -> &mut Fault {
        if control { &mut self.control_fault } else { &mut self.out_fault }
    }

    /// The device is as after a bus reset: not configured, nothing halted.
    fn reset(&mut self) {
        self.polled = 0;
        self.halted = 0;
        self.queue.clear();
        self.requests.clear();
        self.held.clear();
    }

    fn first_in(&self) -> Result<u8, String> {
        let d = self.model.as_ref().ok_or("it is not plugged in")?.describe();
        endpoints(&d.configuration).into_iter().map(|e| e.address).find(|a| a & 0x80 != 0).ok_or("it has no IN endpoint".into())
    }

    /// Gives the IN endpoints packets for the host. One that was never
    /// polled keeps its last one only.
    fn send_all(&mut self, packets: Vec<Packet>) -> Result<(), String> {
        for p in packets {
            if self.polled & 1 << (p.endpoint & 15) == 0 {
                self.queue.retain(|q| q.0 != p.endpoint);
            }
            self.queue.push_back((p.endpoint, Next::Report(p.data)));
        }
        self.serve()
    }

    /// Answers the host's requests on IN endpoints that have something for
    /// it, or are halted.
    fn serve(&mut self) -> Result<(), String> {
        let mut k = 0;
        while k < self.requests.len() {
            let ep = self.requests[k].body[0];
            let halted = self.halted & 1 << (ep & 15) != 0;
            let next = match self.queue.iter().position(|q| q.0 == ep) {
                _ if halted => Some(Next::Stall),
                Some(n) => self.queue.remove(n).map(|q| q.1),
                None => None,
            };
            let Some(next) = next else {
                k += 1;
                continue;
            };
            let h = self.requests.remove(k);
            match next {
                Next::Report(data) => {
                    self.reports += 1;
                    self.finish(&h, Status::Success, &data)?;
                }
                Next::Stall => {
                    self.halted |= 1 << (ep & 15);
                    self.finish(&h, Status::Stall, &[])?;
                }
                Next::Fail => self.finish(&h, Status::IoError, &[])?,
            }
        }
        Ok(())
    }

    fn handle(&mut self, p: Redir) -> Result<(), String> {
        let first = p.body.first().copied().unwrap_or(0);
        match p.kind {
            redir::DEVICE_DISCONNECT_ACK => self.leaving = false,
            // What was sent before QEMU saw the device go.
            _ if self.model.is_none() => {}
            redir::RESET => self.reset(),
            redir::SET_CONFIGURATION | redir::GET_CONFIGURATION => {
                let c = if p.kind == redir::SET_CONFIGURATION { first } else { 1 };
                self.send(redir::CONFIGURATION_STATUS, p.id, &[Status::Success as u8, c])?;
            }
            redir::SET_ALT_SETTING | redir::GET_ALT_SETTING => {
                let alt = if p.kind == redir::SET_ALT_SETTING { p.body.get(1).copied().unwrap_or(0) } else { 0 };
                self.send(redir::ALT_SETTING_STATUS, p.id, &[Status::Success as u8, first, alt])?;
            }
            redir::CANCEL_DATA_PACKET => {
                // Answered already, unless it still waits.
                let waits = |h: &mut Held| h.id == p.id;
                let cancelled: Vec<Held> = self.requests.extract_if(.., waits).chain(self.held.extract_if(.., waits)).collect();
                for h in cancelled {
                    self.finish(&h, Status::Cancelled, &[])?;
                }
            }
            redir::CONTROL_PACKET | redir::BULK_PACKET => self.transfer(p.kind, p.id, p.body)?,
            // Filters and what belongs to isochronous and buffered bulk
            // endpoints, which no model has.
            _ => {}
        }
        Ok(())
    }

    /// Ends a transfer with `status`.
    fn finish(&mut self, h: &Held, status: Status, data: &[u8]) -> Result<(), String> {
        let body = match Setup::parse(&h.body) {
            Some(s) if h.kind == redir::CONTROL_PACKET => s.answer(status, data),
            Some(_) => redir::bulk_answer(&h.body, status, data),
            None => return Err(format!("a transfer of {} bytes", h.body.len())),
        };
        self.send(h.kind, h.id, &body)
    }

    fn transfer(&mut self, kind: u32, id: u64, body: Vec<u8>) -> Result<(), String> {
        let control = kind == redir::CONTROL_PACKET;
        let h = Held { kind, id, body };
        if !control && h.body.len() >= redir::BULK_HEADER && h.body[0] & 0x80 != 0 {
            let (ep, bit) = (h.body[0], 1u16 << (h.body[0] & 15));
            self.requests.push(h);
            if self.polled & bit == 0 {
                self.polled |= bit;
                let packets = self.model.as_mut().map(|m| m.polled(ep)).unwrap_or_default();
                self.queue.extend(packets.into_iter().map(|p| (p.endpoint, Next::Report(p.data))));
            }
            return self.serve();
        }
        match self.fault(control) {
            Fault::None => {}
            Fault::Stall(n) => {
                *n -= 1;
                if *n == 0 {
                    *self.fault(control) = Fault::None;
                }
                return self.finish(&h, Status::Stall, &[]);
            }
            Fault::Hang => {
                self.held.push(h);
                return Ok(());
            }
        }
        if control {
            let setup = Setup::parse(&h.body).ok_or("a control request cut short")?;
            let data = h.body[redir::CONTROL_HEADER..].to_vec();
            let (answer, packets) = self.request(&setup, &data);
            match answer {
                Some(a) => self.finish(&h, Status::Success, &a[..a.len().min(usize::from(setup.length))])?,
                None => self.finish(&h, Status::Stall, &[])?,
            }
            return self.send_all(packets);
        }
        let Some(data) = h.body.get(redir::BULK_HEADER..) else { return Err("an OUT packet cut short".into()) };
        let endpoint = h.body[0];
        let packets = self.output(endpoint, data);
        self.finish(&h, Status::Success, &[])?;
        self.send_all(packets)
    }

    fn output(&mut self, endpoint: u8, data: &[u8]) -> Vec<Packet> {
        self.outs.push((endpoint, data.to_vec()));
        self.model.as_mut().map(|m| m.output(endpoint, data)).unwrap_or_default()
    }

    /// A control request: its answer (None: a stall), and packets it makes
    /// the device send.
    fn request(&mut self, s: &Setup, data: &[u8]) -> (Option<Vec<u8>>, Vec<Packet>) {
        let Some(model) = self.model.as_mut() else { return (None, Vec::new()) };
        let d = model.describe();
        let (kind, number) = ((s.value >> 8) as u8, s.value as u8);
        let answer = match (s.request_type, s.request) {
            // GET_DESCRIPTOR: device, configuration, string, HID report.
            (0x80, 6) if kind == 1 => Some(d.device.to_vec()),
            (0x80, 6) if kind == 2 && number == 0 => Some(d.configuration),
            (0x80, 6) if kind == 3 && number == 0 => Some(vec![4, 3, 0x09, 0x04]),
            (0x80, 6) if kind == 3 && usize::from(number) <= d.strings.len() => {
                let text: Vec<u8> = d.strings[usize::from(number) - 1].encode_utf16().flat_map(u16::to_le_bytes).collect();
                Some([&[text.len() as u8 + 2, 3], &text[..]].concat())
            }
            (0x81, 6) if kind == 0x22 && s.index == 0 && !d.report.is_empty() => Some(d.report),
            // GET_STATUS of the device, an interface, an endpoint.
            (0x80 | 0x81, 0) => Some(vec![0, 0]),
            (0x82, 0) => Some(vec![u8::from(s.index & 0x80 != 0 && self.halted & 1 << (s.index & 15) != 0), 0]),
            // CLEAR_FEATURE and SET_FEATURE of an endpoint's halt.
            (0x02, 1) if s.value == 0 => {
                self.halts_cleared += 1;
                if s.index & 0x80 != 0 {
                    self.halted &= !(1 << (s.index & 15));
                }
                Some(Vec::new())
            }
            (0x02, 3) if s.value == 0 => {
                if s.index & 0x80 != 0 {
                    self.halted |= 1 << (s.index & 15);
                }
                Some(Vec::new())
            }
            // HID: SET_IDLE, SET_PROTOCOL, SET_REPORT.
            (0x21, 0x0A | 0x0B) if !d.report.is_empty() => Some(Vec::new()),
            (0x21, 0x09) if !d.report.is_empty() => return (Some(Vec::new()), self.output(0, data)),
            _ => model.control(s, data),
        };
        (answer, Vec::new())
    }
}

struct Endpoint {
    address: u8,
    attributes: u8,
    max_packet: u16,
    interval: u8,
    interface: u8,
}

/// The endpoints of the interfaces' alternate setting 0.
fn endpoints(configuration: &[u8]) -> Vec<Endpoint> {
    let (mut out, mut interface, mut alt) = (Vec::new(), 0, 0);
    for d in items(configuration) {
        match d[1] {
            4 => (interface, alt) = (d[2], d[3]),
            5 if alt == 0 => out.push(Endpoint { address: d[2], attributes: d[3], max_packet: u16::from_le_bytes([d[4], d[5]]), interval: d[6], interface }),
            _ => {}
        }
    }
    out
}

/// The descriptors in a configuration descriptor.
fn items(mut b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while b.len() >= 2 && b[0] >= 2 && usize::from(b[0]) <= b.len() {
        let (d, rest) = b.split_at(usize::from(b[0]));
        out.push(d);
        b = rest;
    }
    out
}

/// The interface and endpoint lists for QEMU. Interrupt endpoints are
/// called bulk ones (the guest reads the real type in the descriptor):
/// QEMU keeps one report of an interrupt IN endpoint for the guest and
/// drops those that come before it is taken, and ends a packet to an
/// interrupt OUT endpoint itself, at once. On a bulk endpoint it asks for
/// every transfer and waits for the answer, so no report is lost and the
/// guest sees when the harness took a packet, and its stalls.
fn lists(configuration: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let interfaces: Vec<&[u8]> = items(configuration).into_iter().filter(|d| d[1] == 4 && d[3] == 0).collect();
    let mut info = (interfaces.len() as u32).to_le_bytes().to_vec();
    for field in [2, 5, 6, 7] {
        let mut row = [0u8; 32];
        for (r, d) in row.iter_mut().zip(&interfaces) {
            *r = d[field];
        }
        info.extend(row);
    }
    let (mut types, mut intervals, mut owners, mut sizes) = ([redir::TYPE_INVALID; 32], [0u8; 32], [0u8; 32], [0u16; 32]);
    for i in [0, 16] {
        types[i] = redir::TYPE_CONTROL;
        sizes[i] = 64;
    }
    for e in endpoints(configuration) {
        let i = redir::endpoint_index(e.address);
        types[i] = if e.attributes & 3 == redir::TYPE_INTERRUPT { redir::TYPE_BULK } else { e.attributes & 3 };
        intervals[i] = e.interval;
        owners[i] = e.interface;
        sizes[i] = e.max_packet;
    }
    let mut eps = [types, intervals, owners].concat();
    eps.extend(sizes.iter().flat_map(|s| s.to_le_bytes()));
    (info, eps)
}
