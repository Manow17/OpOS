//! The first OpOS user program.
#![no_std]
#![no_main]

use opos_rt::println;

opos_rt::entry!(main);

fn main(_arg: u64) -> u32 {
    println!(
        "Hello from user mode! pid {} tid {} on CPU {}, TEB {:#x}, PEB {:#x}",
        opos_rt::pid(),
        opos_rt::tid(),
        opos_rt::processor(),
        opos_rt::teb(),
        opos_rt::peb()
    );
    0
}
