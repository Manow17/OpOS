//! 16550 UART on COM1, used for the kernel log and the automated tests.

use crate::arch::port::{inb, outb};
use crate::sync::SpinLock;
use core::fmt;

const COM1: u16 = 0x3F8;

pub struct Serial {
    present: bool,
}

pub static SERIAL: SpinLock<Serial> = SpinLock::new(Serial { present: false });

pub fn init() {
    // SAFETY: standard 16550 programming on the COM1 ports.
    let present = unsafe {
        outb(COM1 + 1, 0x00); // no interrupts
        outb(COM1 + 3, 0x80); // DLAB on
        outb(COM1, 0x01); // divisor 1 = 115200 baud
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03); // 8N1, DLAB off
        outb(COM1 + 2, 0xC7); // enable and clear FIFOs
        outb(COM1 + 4, 0x1E); // loopback mode for a self-test
        outb(COM1, 0xAE);
        let ok = inb(COM1) == 0xAE;
        outb(COM1 + 4, 0x0F); // normal mode, DTR/RTS/OUT1/OUT2
        ok
    };
    SERIAL.lock().present = present;
}

impl Serial {
    fn write_byte(&mut self, byte: u8) {
        if !self.present {
            return;
        }
        let mut spins = 0u32;
        // SAFETY: COM1 line status / data registers.
        unsafe {
            while inb(COM1 + 5) & 0x20 == 0 {
                spins += 1;
                if spins > 1_000_000 {
                    self.present = false; // the UART stopped responding
                    return;
                }
                core::hint::spin_loop();
            }
            outb(COM1, byte);
        }
    }
}

impl fmt::Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(b);
        }
        Ok(())
    }
}

/// # Safety
/// Panic path only.
pub unsafe fn force_unlock() {
    unsafe { SERIAL.force_unlock() };
}
