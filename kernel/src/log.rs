//! Kernel printing: every message goes to the serial port and the console.

use crate::{console, serial};
use core::fmt::{self, Write};

pub fn print(args: fmt::Arguments) {
    let _ = serial::SERIAL.lock().write_fmt(args);
    if let Some(c) = console::CONSOLE.lock().as_mut() {
        let _ = c.write_fmt(args);
    }
}

/// Prints in `rgb` on the console (plain text on serial).
pub fn print_colored(rgb: u32, args: fmt::Arguments) {
    console::set_color(rgb);
    print(args);
    console::set_color(console::FG);
}

/// Prints `[ tag ] message` with a coloured tag.
pub fn status(rgb: u32, tag: &str, args: fmt::Arguments) {
    print(format_args!("["));
    print_colored(rgb, format_args!("{tag}"));
    print(format_args!("] {}\n", args));
}

macro_rules! kprint {
    ($($arg:tt)*) => { $crate::log::print(format_args!($($arg)*)) };
}

macro_rules! kprintln {
    () => { $crate::log::print(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::log::print(format_args!("{}\n", format_args!($($arg)*))) };
}

macro_rules! kcolor {
    ($rgb:expr, $($arg:tt)*) => { $crate::log::print_colored($rgb, format_args!($($arg)*)) };
}

macro_rules! kok {
    ($($arg:tt)*) => { $crate::log::status($crate::console::GREEN, "  ok  ", format_args!($($arg)*)) };
}

macro_rules! kwarn {
    ($($arg:tt)*) => { $crate::log::status($crate::console::YELLOW, " warn ", format_args!($($arg)*)) };
}
