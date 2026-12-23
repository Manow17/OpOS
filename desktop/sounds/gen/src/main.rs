//! opos-soundgen: writes OpOS's system sounds as WAV files and prints how
//! long and how loud each is.
//!
//! `cargo run -p opos-soundgen --release -- desktop/sounds/media` writes the
//! files (they are committed; a test checks that the generator still writes
//! the same bytes). It plays nothing.

use opos_soundgen::{db, make, measure};

fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: opos-soundgen OUT_DIR");
        std::process::exit(2);
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).expect("creating the output directory");
    println!("{:<36} {:>5} {:>10} {:>18}", "file", "ms", "peak dBFS", "loudest 100ms dBFS");
    for (name, data) in make() {
        std::fs::write(dir.join(name), &data).expect("writing a sound");
        let m = measure(&data);
        println!("{name:<36} {:>5} {:>10.1} {:>18.1}", m.ms, db(m.peak), db(m.rms));
    }
}
