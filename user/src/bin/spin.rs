//! Burns CPU in user mode: for `arg` milliseconds, or forever if `arg` is 0.
//! Two special arguments block forever instead, so tests can kill a process
//! that sits in a wait: `u64::MAX` waits for an event that is never set,
//! `u64::MAX - 1` sleeps.
#![no_std]
#![no_main]

opos_rt::entry!(main);

const SLEEP_FOREVER: u64 = u64::MAX - 1;

/// Gives the image a writable data page (the kernel tests use it).
static mut ROUNDS: u64 = 0;

fn main(ms: u64) -> u32 {
    match ms {
        u64::MAX => {
            let Ok(e) = opos_rt::create_event(true, false) else { return 3 };
            opos_rt::wait(e, None);
            return 4;
        }
        SLEEP_FOREVER => {
            opos_rt::sleep_ms(u64::MAX / 20_000);
            return 4;
        }
        _ => {}
    }
    let start = opos_rt::now_us();
    let mut x: u64 = 1;
    loop {
        for _ in 0..10_000 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        }
        core::hint::black_box(x);
        // SAFETY: only this thread touches it.
        unsafe { core::ptr::write_volatile(&raw mut ROUNDS, x) };
        if ms != 0 && opos_rt::now_us() - start >= ms * 1000 {
            return 0;
        }
    }
}
