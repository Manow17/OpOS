//! Text output through the firmware console (UEFI ConOut).

use crate::efi::SimpleTextOutput;
use core::fmt;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

static CON_OUT: AtomicPtr<SimpleTextOutput> = AtomicPtr::new(null_mut());

pub fn init(con_out: *mut SimpleTextOutput) {
    CON_OUT.store(con_out, Ordering::Relaxed);
}

/// Must be called once boot services are gone; later prints are dropped.
pub fn disable() {
    CON_OUT.store(null_mut(), Ordering::Relaxed);
}

struct Writer;

impl fmt::Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let out = CON_OUT.load(Ordering::Relaxed);
        if out.is_null() {
            return Ok(());
        }
        let mut buf = [0u16; 130];
        let mut n = 0;
        let flush = |buf: &mut [u16; 130], n: &mut usize| {
            buf[*n] = 0;
            // SAFETY: `out` is the firmware console and boot services are active.
            unsafe { ((*out).output_string)(out, buf.as_ptr()) };
            *n = 0;
        };
        for ch in s.chars() {
            if ch == '\n' {
                buf[n] = u16::from(b'\r');
                n += 1;
            }
            let mut units = [0u16; 2];
            for &u in ch.encode_utf16(&mut units).iter() {
                buf[n] = u;
                n += 1;
            }
            if n >= 126 {
                flush(&mut buf, &mut n);
            }
        }
        if n > 0 {
            flush(&mut buf, &mut n);
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments) {
    let _ = fmt::Write::write_fmt(&mut Writer, args);
}

macro_rules! println {
    () => { $crate::conout::print(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::conout::print(format_args!("{}\n", format_args!($($arg)*))) };
}
