//! Xbox One and Series pads: the Gaming Input Protocol over USB,
//! [MS-GIPUSB] 1.0. Section numbers below are that document's.
//!
//! * **Messages** (2.2.10): every packet holds one or more, each with a
//!   header of its kind, flags, sequence and length; [`messages`] walks
//!   them.
//! * **From the pad** (3.1.5.5, 3.1.5.6): [`input`] reads what a gamepad
//!   sends: Hello, its status, the guide button, the input report.
//! * **To the pad**: [`set_state`], [`led`] and [`rumble`] build what the
//!   host sends.
//! * [`Host`] is the host's side of the conversation: it answers a Hello,
//!   and keeps the state that the reports and the guide button's own
//!   messages make together.
//! * **The device's side** ([`hello`], [`gamepad`], [`output`] and the
//!   others) is for the tests and for the pads the test harness plays.
//!
//! The host does not ask for a pad's metadata (2.2.2). A pad sends it in
//! fragments that the host has to acknowledge with Protocol Control
//! messages (3.1.5.1), whose payload the document names and does not lay
//! out. It is not needed either: Set Device State START is an answer to
//! Hello as good as a metadata request (2.2.1), and a gamepad's report is
//! the same whatever its metadata says.

use crate::{Error, State, button, word};

/// Bits 7:5 of a message's kind are its data class (2.2.10.1); the classes
/// from here on are reserved.
const CLASS_RESERVED: u8 = 0x80;

// The messages of a gamepad (3.1.5.4). System messages:
pub const HELLO: u8 = 0x02;
pub const STATUS: u8 = 0x03;
/// Upstream the response, downstream the request.
pub const METADATA: u8 = 0x04;
pub const DEVICE_STATE: u8 = 0x05;
pub const GUIDE: u8 = 0x07;
pub const LED: u8 = 0x0A;
// And vendor messages:
pub const MOTORS: u8 = 0x09;
pub const GAMEPAD: u8 = 0x20;
pub const OVERFLOW: u8 = 0x26;

// The flags of a message (2.2.10.2).
/// The payload is a part of a longer message.
pub const FRAGMENT: u8 = 0x80;
/// It is the first part (only with [`FRAGMENT`]).
pub const FIRST: u8 = 0x40;
pub const SYSTEM: u8 = 0x20;
/// The sender wants an acknowledgement.
pub const ACKNOWLEDGE: u8 = 0x10;
const FLAG_RESERVED: u8 = 0x08;
/// Which device behind the pad a message is about; 0 is the pad itself.
pub const EXPANSION: u8 = 0x07;

// The states of Set Device State (3.1.5.5.5).
pub const START: u8 = 0x00;
pub const STOP: u8 = 0x01;
pub const FULL_POWER: u8 = 0x03;
pub const OFF: u8 = 0x04;
pub const QUIESCE: u8 = 0x05;
pub const RESET: u8 = 0x07;

/// The guide button's light: on (3.1.5.5.7).
pub const LED_ON: u8 = 0x01;
const LED_RAMP: u8 = 0x0D;
/// The brightest the guide button's light may be, in percent.
pub const LED_BRIGHTEST: u8 = 47;
/// How bright this host lights it.
const BRIGHTNESS: u8 = 20;

/// The key the guide button travels as (2.2.2.4.1).
const VK_LWIN: u8 = 0x5B;

// ---------------------------------------------------------- messages ----

/// One message of a packet (2.2.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub kind: u8,
    pub flags: u8,
    /// Never 0.
    pub sequence: u8,
    pub part: Part,
    pub payload: &'a [u8],
}

/// What of a message a payload is (3.1.5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    /// The first fragment of a message of `total` bytes.
    First { total: u32 },
    /// The fragment at `offset`; an empty one ends the transfer.
    Next { offset: u32 },
}

impl Message<'_> {
    fn is_system(&self) -> bool {
        self.flags & SYSTEM != 0
    }

    /// Whether it is about the pad itself, in one piece.
    fn is_primary(&self) -> bool {
        self.flags & EXPANSION == 0 && self.part == Part::Whole
    }
}

/// The messages of a packet, in order (3.1.5.3). A message that is not
/// well formed is an error, and the last item: where the next one would
/// begin is not known.
pub fn messages(packet: &[u8]) -> Messages<'_> {
    Messages { rest: packet }
}

pub struct Messages<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Messages<'a> {
    type Item = Result<Message<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let (item, rest) = match message(self.rest) {
            Ok((m, rest)) => (Ok(m), rest),
            Err(e) => (Err(e), &[][..]),
        };
        self.rest = rest;
        Some(item)
    }
}

/// The message `b` begins with, and what follows it.
fn message(b: &[u8]) -> Result<(Message<'_>, &[u8]), Error> {
    let &[kind, flags, sequence, ref rest @ ..] = b else { return Err(Error::Short) };
    if kind >= CLASS_RESERVED {
        return Err(Error::Unknown);
    }
    if flags & FLAG_RESERVED != 0 || sequence == 0 {
        return Err(Error::Value);
    }
    let (len, mut rest) = number(rest)?;
    let mut part = Part::Whole;
    if flags & FRAGMENT != 0 {
        let (n, after) = number(rest)?;
        rest = after;
        part = if flags & FIRST != 0 { Part::First { total: n } } else { Part::Next { offset: n } };
    }
    if matches!(part, Part::First { total } if total < len) {
        return Err(Error::Length);
    }
    let (payload, rest) = rest.split_at_checked(len as usize).ok_or(Error::Short)?;
    Ok((Message { kind, flags, sequence, part, payload }, rest))
}

/// How many bytes may extend the first one of a header's length (2.2.10.4).
const EXTENSIONS: usize = 4;

/// A header's length, total or offset, and what follows it: seven bits a
/// byte, the lowest first, bit 7 saying that another byte follows.
fn number(b: &[u8]) -> Result<(u32, &[u8]), Error> {
    let mut n = 0u64;
    for i in 0..=EXTENSIONS {
        let byte = *b.get(i).ok_or(Error::Short)?;
        n |= u64::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok((u32::try_from(n).map_err(|_| Error::Length)?, &b[i + 1..]));
        }
    }
    Err(Error::Length)
}

/// The sequence number after `sequence`: 1 to 255 and round again, as 0 is
/// reserved (2.2.10.3).
pub fn next(sequence: u8) -> u8 {
    sequence.checked_add(1).unwrap_or(1)
}

// ------------------------------------------------------ from the pad ----

/// What a pad says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input<'a> {
    Hello(Hello),
    Status(Status),
    /// The guide button is down.
    Guide(bool),
    /// The input report. `state` never has the guide button, `rest` is
    /// what the pad appends for its maker and for [`functions`].
    Gamepad { state: State, rest: &'a [u8] },
    /// What did not fit into the input report (3.1.5.6.1.4).
    Overflow(&'a [u8]),
    /// Nothing for a gamepad's host: another kind, a fragment, or a device
    /// attached to the pad.
    Other,
}

/// Hello (3.1.5.5.1): what a pad is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// 48 bits; differs between any two devices.
    pub device: u64,
    pub vendor: u16,
    pub product: u16,
    /// Major, minor, build, revision; never all 0.
    pub firmware: [u16; 4],
    /// Major and minor, as the versions below.
    pub hardware: [u8; 2],
    pub radio: [u8; 2],
    pub security: [u8; 2],
    pub protocol: [u8; 2],
}

/// The status of a pad (3.1.5.5.2.2): its power and its battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// The status field: power level, charge, battery's kind and level,
    /// two bits each from the top.
    pub field: u8,
    /// Its controls moved in the last 20 seconds.
    pub active: bool,
    /// How many events (faults, lost connections) it tells of.
    pub events: u8,
}

impl Status {
    /// It is about to power off or to reset itself.
    pub fn powering_off(&self) -> bool {
        self.field >> 6 == 0
    }
}

/// Reads a message as one from a pad. A message that only the host sends
/// is [`Error::Unknown`], as is a system message sent as a vendor's or the
/// other way round.
pub fn input<'a>(m: &Message<'a>) -> Result<Input<'a>, Error> {
    if !m.is_primary() {
        return Ok(Input::Other);
    }
    match (m.kind, m.is_system()) {
        (HELLO, true) => read_hello(m.payload).map(Input::Hello),
        (STATUS, true) => read_status(m.payload).map(Input::Status),
        (GUIDE, true) => read_guide(m.payload).map(Input::Guide),
        (GAMEPAD, false) => read_gamepad(m.payload),
        (OVERFLOW, false) => Ok(Input::Overflow(m.payload)),
        (HELLO | STATUS | GUIDE | GAMEPAD | OVERFLOW | DEVICE_STATE | LED | MOTORS, _) => Err(Error::Unknown),
        _ => Ok(Input::Other),
    }
}

const HELLO_BYTES: usize = 28;

fn read_hello(p: &[u8]) -> Result<Hello, Error> {
    if p.len() != HELLO_BYTES {
        return Err(Error::Length);
    }
    let mut id = [0; 8];
    id.copy_from_slice(&p[..8]);
    let pair = |at: usize| [p[at], p[at + 1]];
    let h = Hello {
        device: u64::from_le_bytes(id),
        vendor: word(p, 8),
        product: word(p, 10),
        firmware: [word(p, 12), word(p, 14), word(p, 16), word(p, 18)],
        hardware: pair(20),
        radio: pair(22),
        security: pair(24),
        protocol: pair(26),
    };
    // A host answers only an ID whose two highest bytes are 0; firmware
    // 0.0.0.0 is not valid (the document's product note 3), and the
    // protocol described is version 1.
    if h.device >> 48 != 0 || h.firmware == [0; 4] || h.protocol[0] != 1 {
        return Err(Error::Value);
    }
    Ok(h)
}

/// Bytes of the extended status without events, and of one event.
const STATUS_BYTES: usize = 4;
const EVENT_BYTES: usize = 10;

/// The old status of one byte (3.1.5.5.2.1), the extended one, and that
/// with its count of events and room for three to five of them.
fn read_status(p: &[u8]) -> Result<Status, Error> {
    let (extended, events) = match p.len() {
        1 => (0, 0),
        STATUS_BYTES => (p[1], 0),
        35 | 45 | 55 => (p[1], p[4]),
        _ => return Err(Error::Length),
    };
    let field = p[0];
    let reserved = |shift: u32| field >> shift & 3 == 3;
    // Power level, charge and the battery's kind have no value 3.
    if extended & !3 != 0 || reserved(6) || reserved(4) || reserved(2) {
        return Err(Error::Value);
    }
    if (extended & 2 != 0) != (p.len() > STATUS_BYTES) {
        return Err(Error::Length);
    }
    if events != 0 && STATUS_BYTES + 1 + usize::from(events) * EVENT_BYTES > p.len() {
        return Err(Error::Value);
    }
    Ok(Status { field, active: extended & 1 != 0, events })
}

/// The guide button (3.1.5.5.6). The document gives its payload two bytes
/// (3.1.5.4) and says that the button travels as the key 0x5B (2.2.2.4.1),
/// but not which byte is which. So either order is read: one byte is the
/// key, the other 1 while it is down and 0 when it was released.
fn read_guide(p: &[u8]) -> Result<bool, Error> {
    match *p {
        [down @ (0 | 1), VK_LWIN] | [VK_LWIN, down @ (0 | 1)] => Ok(down == 1),
        [_, _] => Err(Error::Value),
        _ => Err(Error::Length),
    }
}

/// Bytes of the part of the input report that every gamepad has.
const GAMEPAD_BYTES: usize = 14;
/// The most a 10-bit trigger gives.
const TRIGGER_MAX: u16 = 1023;

/// The report's button bits, and XInput's (3.1.5.6.1.1). Bit 0 is reserved
/// and bit 1 only keeps the pad awake.
const BUTTONS: [(u16, u16); 14] = [
    (0x0004, button::START),
    (0x0008, button::BACK),
    (0x0010, button::A),
    (0x0020, button::B),
    (0x0040, button::X),
    (0x0080, button::Y),
    (0x0100, button::UP),
    (0x0200, button::DOWN),
    (0x0400, button::LEFT),
    (0x0800, button::RIGHT),
    (0x1000, button::LEFT_SHOULDER),
    (0x2000, button::RIGHT_SHOULDER),
    (0x4000, button::LEFT_THUMB),
    (0x8000, button::RIGHT_THUMB),
];

fn read_gamepad(p: &[u8]) -> Result<Input<'_>, Error> {
    let (report, rest) = p.split_at_checked(GAMEPAD_BYTES).ok_or(Error::Length)?;
    let bits = word(report, 0);
    let trigger = |at: usize| (word(report, at).min(TRIGGER_MAX) >> 2) as u8;
    let stick = |at: usize| word(report, at) as i16;
    let state = State {
        buttons: BUTTONS.iter().filter(|(bit, _)| bits & bit != 0).fold(0u16, |all, (_, b)| all | b),
        left_trigger: trigger(2),
        right_trigger: trigger(4),
        left_x: stick(6),
        left_y: stick(8),
        right_x: stick(10),
        right_y: stick(12),
    };
    Ok(Input::Gamepad { state, rest })
}

/// How many console functions a pad can ask for at once.
pub const FUNCTIONS: usize = 18;
const FUNCTION_SHARE: u8 = 0x01;

/// The console functions asked for (3.1.5.6.1.3.1): the last bytes of an
/// input report's `rest`, or of an overflow message. Only the pad's
/// metadata says whether it sends them; without it, bytes of its maker's
/// may be taken for them.
pub fn functions(rest: &[u8]) -> Option<&[u8; FUNCTIONS]> {
    rest.last_chunk()
}

/// Whether the share button is among the functions (3.1.5.6.1.3.2).
pub fn share(functions: &[u8; FUNCTIONS]) -> bool {
    functions.contains(&FUNCTION_SHARE)
}

// -------------------------------------------------------- to the pad ----

/// A message of the pad itself, in one piece; `N` is 4 more than `P`.
fn whole<const P: usize, const N: usize>(kind: u8, flags: u8, sequence: u8, payload: [u8; P]) -> [u8; N] {
    const { assert!(N == P + 4 && P < 0x80) };
    let mut m = [0; N];
    m[..4].copy_from_slice(&[kind, flags, sequence, P as u8]);
    m[4..].copy_from_slice(&payload);
    m
}

/// Set Device State (3.1.5.5.5).
pub fn set_state(sequence: u8, state: u8) -> [u8; 5] {
    whole(DEVICE_STATE, SYSTEM, sequence, [state])
}

/// The guide button's light (3.1.5.5.7); `intensity` in percent, up to
/// [`LED_BRIGHTEST`].
pub fn led(sequence: u8, pattern: u8, intensity: u8) -> [u8; 7] {
    whole(LED, SYSTEM, sequence, [0, pattern, intensity.min(LED_BRIGHTEST)])
}

/// The two vibration motors (3.1.5.6.1), in XInput's terms: `low` the
/// left, slow one, `high` the right, fast one. The triggers' own motors
/// are left alone, as XInput has no word for them. Vendor messages count
/// their `sequence` apart from the system's (2.2.10.3).
///
/// XInput's motors run until they are told otherwise, a pad's for a time:
/// here the longest there is, 256 times 2.55 s, about 11 minutes unless it
/// is sent again.
pub fn rumble(sequence: u8, low: u16, high: u16) -> [u8; 13] {
    let (duration, repeat) = if low == 0 && high == 0 { (0, 0) } else { (255, 255) };
    whole(MOTORS, 0, sequence, [0, 0b0011, 0, 0, percent(low), percent(high), duration, 0, repeat])
}

/// A motor's speed in percent: 0 only when it is to stand still.
fn percent(speed: u16) -> u8 {
    let rounded = (u32::from(speed) * 100 + 0x7FFF) / 0xFFFF;
    rounded.max(u32::from(speed != 0)) as u8
}

// ---------------------------------------------------------- the host ----

/// The host's side of the conversation with one pad (3.1.1).
#[derive(Clone, Copy, Debug, Default)]
pub struct Host {
    /// Of the last system message sent.
    sequence: u8,
    ready: bool,
    guide: bool,
    /// The last input report's; None until there is one.
    report: Option<State>,
}

impl Host {
    pub const fn new() -> Host {
        Host { sequence: 0, ready: false, guide: false, report: None }
    }

    /// Whether the pad was started, or sends reports already.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// The pad's state with its guide button; None until its first input
    /// report, which is also what shows that it is a gamepad.
    pub fn state(&self) -> Option<State> {
        self.report.map(|s| State { buttons: s.buttons | if self.guide { button::GUIDE } else { 0 }, ..s })
    }

    /// Takes a packet from the pad and sends what it calls for. True when
    /// [`state`](Self::state) is news: an input report came (they come
    /// when something changed), the guide button moved, or the pad left.
    ///
    /// The messages of a packet are taken in order up to the first bad
    /// one; those before it count. If they brought a new state the answer
    /// is `Ok(true)` all the same, so an error means that there is nothing
    /// to report.
    pub fn packet(&mut self, packet: &[u8], send: &mut dyn FnMut(&[u8])) -> Result<bool, Error> {
        let mut news = false;
        for m in messages(packet) {
            match m.and_then(|m| input(&m)) {
                Ok(i) => news |= self.take(&i, send),
                Err(_) if news => break,
                Err(e) => return Err(e),
            }
        }
        Ok(news)
    }

    fn take(&mut self, i: &Input, send: &mut dyn FnMut(&[u8])) -> bool {
        match *i {
            Input::Hello(_) => {
                // Again after a reset of its own: whatever was held is not.
                let news = self.release();
                self.start(send);
                news
            }
            Input::Status(s) if s.powering_off() => {
                self.ready = false;
                self.release()
            }
            Input::Guide(down) => {
                let moved = self.guide != down;
                self.guide = down;
                moved && self.report.is_some()
            }
            Input::Gamepad { state, .. } => {
                self.ready = true;
                self.report = Some(state);
                true
            }
            Input::Status(_) | Input::Overflow(_) | Input::Other => false,
        }
    }

    /// Answers a Hello: START, and the guide button's light, which the
    /// host always sends after it (3.1.5.5.7).
    fn start(&mut self, send: &mut dyn FnMut(&[u8])) {
        self.sequence = next(self.sequence);
        send(&set_state(self.sequence, START));
        self.sequence = next(self.sequence);
        send(&led(self.sequence, LED_ON, BRIGHTNESS));
        self.ready = true;
    }

    /// Lets go of every control; true if the pad had a state.
    fn release(&mut self) -> bool {
        self.guide = false;
        self.report = self.report.map(|_| State::default());
        self.report.is_some()
    }
}

// -------------------------------------------------- the device's side ----

/// A pad's Hello.
pub fn hello(sequence: u8, h: &Hello) -> [u8; 32] {
    let mut p = [0; HELLO_BYTES];
    p[..8].copy_from_slice(&h.device.to_le_bytes());
    let words = [h.vendor, h.product, h.firmware[0], h.firmware[1], h.firmware[2], h.firmware[3]];
    for (to, w) in p[8..20].as_chunks_mut::<2>().0.iter_mut().zip(words) {
        to.copy_from_slice(&w.to_le_bytes());
    }
    for (to, v) in p[20..].as_chunks_mut::<2>().0.iter_mut().zip([h.hardware, h.radio, h.security, h.protocol]) {
        to.copy_from_slice(&v);
    }
    whole(HELLO, SYSTEM, sequence, p)
}

/// The extended status without events.
pub fn status(sequence: u8, field: u8) -> [u8; 8] {
    whole(STATUS, SYSTEM, sequence, [field, 0, 0, 0])
}

/// The guide button's message.
pub fn guide(sequence: u8, down: bool) -> [u8; 6] {
    whole(GUIDE, SYSTEM, sequence, [u8::from(down), VK_LWIN])
}

/// The input report; the guide button is not in it.
pub fn gamepad(sequence: u8, s: &State) -> [u8; 18] {
    whole(GAMEPAD, 0, sequence, report(s))
}

/// The input report of a pad with a share button (3.1.5.6.1.3.2).
pub fn gamepad_share(sequence: u8, s: &State, share: bool) -> [u8; 36] {
    let mut p = [0; GAMEPAD_BYTES + FUNCTIONS];
    p[..GAMEPAD_BYTES].copy_from_slice(&report(s));
    p[GAMEPAD_BYTES] = if share { FUNCTION_SHARE } else { 0 };
    whole(GAMEPAD, 0, sequence, p)
}

fn report(s: &State) -> [u8; GAMEPAD_BYTES] {
    let bits = BUTTONS.iter().filter(|(_, b)| s.buttons & b != 0).fold(0u16, |all, (bit, _)| all | bit);
    // Eight bits spread over ten, so that 255 is the most there is.
    let trigger = |t: u8| u16::from(t) << 2 | u16::from(t) >> 6;
    let sticks = [s.left_x, s.left_y, s.right_x, s.right_y].map(|v| v as u16);
    let words = [bits, trigger(s.left_trigger), trigger(s.right_trigger), sticks[0], sticks[1], sticks[2], sticks[3]];
    let mut p = [0; GAMEPAD_BYTES];
    for (to, w) in p.as_chunks_mut::<2>().0.iter_mut().zip(words) {
        to.copy_from_slice(&w.to_le_bytes());
    }
    p
}

/// What a host says to a pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Set Device State: [`START`] and the others.
    SetState(u8),
    Led { pattern: u8, intensity: u8 },
    /// `mask` and `levels` (in percent): the left and right triggers'
    /// motors (bits 3 and 2), the left and right vibration motors (bits 1
    /// and 0). Times in 10 ms; a duration of 0 stops all.
    Motors { mask: u8, levels: [u8; 4], duration: u8, delay: u8, repeat: u8 },
    /// The host asks for the metadata.
    Metadata,
    Other,
}

/// Reads a message as one from the host: [`input`]'s other direction, with
/// the same rules.
pub fn output(m: &Message) -> Result<Output, Error> {
    if !m.is_primary() {
        return Ok(Output::Other);
    }
    match (m.kind, m.is_system()) {
        (DEVICE_STATE, true) => read_state(m.payload),
        (LED, true) => read_led(m.payload),
        (MOTORS, false) => read_motors(m.payload),
        (METADATA, true) if m.payload.is_empty() => Ok(Output::Metadata),
        (METADATA, true) => Err(Error::Length),
        (HELLO | STATUS | GUIDE | GAMEPAD | OVERFLOW | DEVICE_STATE | LED | MOTORS | METADATA, _) => Err(Error::Unknown),
        _ => Ok(Output::Other),
    }
}

/// One byte (3.1.5.5.5), or 15 in the summary of 3.1.5.4, which does not
/// say what the other 14 are.
fn read_state(p: &[u8]) -> Result<Output, Error> {
    if !matches!(p.len(), 1 | 15) {
        return Err(Error::Length);
    }
    match p[0] {
        state @ (START | STOP | FULL_POWER | OFF | QUIESCE | RESET) => Ok(Output::SetState(state)),
        _ => Err(Error::Value),
    }
}

/// The guide button's light; the same kind with six bytes is the infrared
/// light, which gamepads no longer have (3.1.5.5.8).
fn read_led(p: &[u8]) -> Result<Output, Error> {
    match *p {
        [0, pattern @ (0..=4 | LED_RAMP), intensity @ 0..=LED_BRIGHTEST] => Ok(Output::Led { pattern, intensity }),
        [_, _, _] => Err(Error::Value),
        [_, _, _, _, _, _] => Ok(Output::Other),
        _ => Err(Error::Length),
    }
}

fn read_motors(p: &[u8]) -> Result<Output, Error> {
    let &[command, mask, a, b, c, d, duration, delay, repeat] = p else { return Err(Error::Length) };
    let levels = [a, b, c, d];
    if command != 0 || mask > 0x0F || levels.iter().any(|&l| l > 100) {
        return Err(Error::Value);
    }
    Ok(Output::Motors { mask, levels, duration, delay, repeat })
}
