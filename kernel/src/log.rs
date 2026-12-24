//! Kernel printing: every message goes to the serial port and the console.
//!
//! A reentrant per-CPU print lock keeps lines from different CPUs from
//! interleaving. What is printed while this CPU is writing already (by an
//! exception, or by a value being formatted) is left out: the serial and
//! console locks are held by its own outer frame, which cannot go on before
//! the inner one returns. A panic breaks all three locks first.

use crate::arch::cpu;
use crate::sync::RacyCell;
use crate::{console, percpu, serial};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicUsize, Ordering};

const NO_OWNER: usize = usize::MAX;
static OWNER: AtomicUsize = AtomicUsize::new(NO_OWNER);
static DEPTH: RacyCell<usize> = RacyCell::new(0);
/// The owner is writing: it has the locks of the outputs, or waits for them.
static WRITING: RacyCell<bool> = RacyCell::new(false);

fn cpu_id() -> usize {
    if percpu::ready() { percpu::this().index } else { 0 }
}

/// Holds the print lock; nested `print` calls on the same CPU are allowed.
pub struct PrintGuard {
    irq: bool,
}

pub fn lock() -> PrintGuard {
    let irq = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let me = cpu_id();
    if OWNER.load(Ordering::Acquire) != me {
        while OWNER.compare_exchange(NO_OWNER, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
            if crate::panic::panicking_cpu() == Some(me) {
                // The panicking CPU takes over: everyone else is halted.
                OWNER.store(me, Ordering::Release);
                // SAFETY: we are now the only CPU touching them.
                unsafe {
                    *DEPTH.get() = 0;
                    *WRITING.get() = false;
                }
                break;
            }
            // Interrupts are off while we wait, possibly for a long line on
            // a slow UART: keep answering TLB shootdowns meanwhile.
            if percpu::ready() {
                crate::smp::on_tlb_ipi();
            }
            core::hint::spin_loop();
        }
    }
    // SAFETY: only the owning CPU touches DEPTH.
    unsafe { *DEPTH.get() += 1 };
    PrintGuard { irq }
}

impl Drop for PrintGuard {
    fn drop(&mut self) {
        // SAFETY: we own the lock.
        let outermost = unsafe {
            *DEPTH.get() -= 1;
            *DEPTH.get() == 0
        };
        if outermost {
            OWNER.store(NO_OWNER, Ordering::Release);
        }
        if self.irq {
            cpu::enable_interrupts();
            // A console on virtio-gpu is flushed by the display thread.
            if outermost {
                crate::gui::display::console_written();
            }
        }
    }
}

/// # Safety
/// Panic path only.
pub unsafe fn force_unlock() {
    unsafe {
        *DEPTH.get() = 0;
        *WRITING.get() = false;
    }
    OWNER.store(NO_OWNER, Ordering::Release);
}

pub fn print(args: fmt::Arguments) {
    let _g = lock();
    // SAFETY: only the owning CPU touches WRITING.
    if unsafe { WRITING.get().replace(true) } {
        return;
    }
    // Others take these two without the print lock, and give them back soon.
    let _ = serial::SERIAL.lock().write_fmt(args);
    if let Some(c) = console::CONSOLE.lock().as_mut() {
        let _ = c.write_fmt(args);
    }
    // SAFETY: as above.
    unsafe { *WRITING.get() = false };
}

/// Prints in `rgb` on the console (plain text on serial).
pub fn print_colored(rgb: u32, args: fmt::Arguments) {
    let _g = lock();
    console::set_color(rgb);
    print(args);
    console::set_color(console::FG);
}

/// Prints `[ tag ] message` with a coloured tag.
pub fn status(rgb: u32, tag: &str, args: fmt::Arguments) {
    let _g = lock();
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
