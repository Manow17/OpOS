//! A sound that plays on and on, as a program's player does it: a thread
//! that avrt.dll raised hands the device a short buffer whenever one is back.

use crate::sys;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{boxed::Box, format};

#[repr(C)]
#[derive(Clone, Copy)]
struct WaveHeader {
    data: *mut i16,
    length: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}

/// WAVEFORMATEX, which is packed.
#[repr(C, packed)]
struct WaveFormat {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    align: u16,
    bits: u16,
    extra: u16,
}

#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn waveOutOpen(out: *mut usize, device: u32, format: *const WaveFormat, callback: usize, instance: usize, flags: u32) -> u32;
    fn waveOutPrepareHeader(h: usize, header: *mut WaveHeader, size: u32) -> u32;
    fn waveOutWrite(h: usize, header: *mut WaveHeader, size: u32) -> u32;
    fn waveOutReset(h: usize) -> u32;
    fn waveOutUnprepareHeader(h: usize, header: *mut WaveHeader, size: u32) -> u32;
    fn waveOutClose(h: usize) -> u32;
}

#[link(name = "avrt", kind = "raw-dylib")]
unsafe extern "system" {
    fn AvSetMmThreadCharacteristicsW(name: *const u16, index: *mut u32) -> usize;
}

const RATE: u32 = 48_000;
/// Ten milliseconds of two channels.
const SAMPLES: usize = RATE as usize / 100 * 2;
const BUFFERS: usize = 8;
const WAVE_MAPPER: u32 = u32::MAX;
const CALLBACK_EVENT: u32 = 0x5_0000;
const WHDR_DONE: u32 = 1;
const SIZE: u32 = size_of::<WaveHeader>() as u32;

/// How often the device had played all it had, and how many buffers it took.
pub struct Played {
    pub buffers: u64,
    pub gaps: u64,
}

fn ok(what: &str, r: u32) -> Result<(), String> {
    if r == 0 { Ok(()) } else { Err(format!("{what}: {r}")) }
}

/// Plays until the event `end` is set; `started` is called with the first
/// buffers out.
pub fn play(end: usize, started: impl FnOnce()) -> Result<Played, String> {
    let format = WaveFormat { tag: 1, channels: 2, rate: RATE, bytes_per_second: RATE * 4, align: 4, bits: 16, extra: 0 };
    let back = sys::unnamed_event();
    let (mut device, mut index) = (0, 0);
    let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
    // A quiet triangle of 480 Hz: a buffer holds whole waves.
    let wave = |i: usize| ((i / 2 % 100) as i16 - 50).abs() * 20;
    let mut sound: Box<[i16]> = (0..SAMPLES).map(wave).collect();
    let header = WaveHeader { data: sound.as_mut_ptr(), length: SAMPLES as u32 * 2, recorded: 0, user: 0, flags: 0, loops: 0, next: 0, reserved: 0 };
    let mut headers: Box<[WaveHeader; BUFFERS]> = Box::new([header; BUFFERS]);
    let first = headers.as_mut_ptr();
    let mut played = Played { buffers: 0, gaps: 0 };
    // SAFETY: valid structures; the headers and the sound stay where they
    // are until the device is reset and closed. The device writes a header's
    // flags: they are read as volatile.
    unsafe {
        if AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut index) == 0 {
            return Err("the thread was not raised".into());
        }
        ok("waveOutOpen", waveOutOpen(&mut device, WAVE_MAPPER, &format, back, 0, CALLBACK_EVENT))?;
        for i in 0..BUFFERS {
            ok("waveOutPrepareHeader", waveOutPrepareHeader(device, first.add(i), SIZE))?;
            ok("waveOutWrite", waveOutWrite(device, first.add(i), SIZE))?;
        }
        started();
        while !sys::is_set(end) {
            sys::wait_for(back, 200);
            let done: Vec<usize> = (0..BUFFERS).filter(|&i| (&raw const (*first.add(i)).flags).read_volatile() & WHDR_DONE != 0).collect();
            played.gaps += u64::from(done.len() == BUFFERS);
            for i in done {
                ok("waveOutWrite", waveOutWrite(device, first.add(i), SIZE))?;
                played.buffers += 1;
            }
        }
        waveOutReset(device);
        (0..BUFFERS).for_each(|i| {
            waveOutUnprepareHeader(device, first.add(i), SIZE);
        });
        waveOutClose(device);
    }
    Ok(played)
}
