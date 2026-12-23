//! The scenes and their references by themselves; and the check
//! `10-scenes-against-warp`: every scene on the software GPU, within its
//! tolerance of its reference, and beyond it when drawn wrong.

use crate::change::{Change, changes, over};
use crate::{Case, cases, compare::{bytes, compare}, record::record, run};
use opos_gpu::Device;
use opos_gputypes::Format;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;
use std::{format, println};
use std::string::String;
use std::vec::Vec;

fn reference(case: &Case) -> Result<Vec<u8>, String> {
    let path = format!("{}/warp/{}.raw", env!("CARGO_MANIFEST_DIR"), case.name);
    std::fs::read(&path).map_err(|e| format!("{path}: {e}"))
}

/// What is wrong with each scene, found by eight threads.
fn all(judge: impl Fn(&Case) -> Result<(), String> + Sync) {
    let cases = cases();
    let judge = &judge;
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = (0..8).map(|n| {
            let mine = cases.iter().skip(n).step_by(8);
            s.spawn(move || mine.filter_map(|c| judge(c).err().map(|e| format!("{}: {e}", c.name))).collect::<Vec<_>>())
        }).collect();
        parts.into_iter().flat_map(|p| p.join().expect("a scene panicked")).collect()
    });
    assert!(wrong.is_empty(), "{} of {} scenes:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn every_scene_has_a_reference() {
    let mut names: Vec<String> = cases().iter().map(|c| format!("{}.raw", c.name)).collect();
    all(|case| {
        let [w, h] = case.size;
        let (want, got) = (w * h * bytes(case.format).map_err(|e| format!("{e:?}"))?, reference(case)?.len());
        if got != want as usize {
            return Err(format!("{got} bytes, not {want}"));
        }
        let t = case.tolerance;
        if (t.channel > 1 || t.pixels > 0) && t.why.is_empty() {
            return Err(String::from("a tolerance without a reason"));
        }
        Ok(())
    });
    // And no other pictures lie there.
    let folder = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/warp")).unwrap();
    let mut there: Vec<String> = folder.map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|f| f.ends_with(".raw")).collect();
    names.sort();
    there.sort();
    assert_eq!(names, there);
}

/// The layer takes every scene, which can go wrong in both ways.
#[test]
fn every_scene_is_drawn_and_can_be_wrong() {
    all(|case| {
        let list = changes(&record(case).map_err(|e| format!("{e:?}"))?.commands);
        let some = |shifted| list.iter().any(|c| matches!(c.0, Change::Shifted(_)) == shifted);
        if some(false) && some(true) { Ok(()) } else { Err("no draw that could be missing or shifted".into()) }
    });
}

/// A pixel anywhere that is off by one step more than allowed.
#[test]
fn a_wrong_pixel_is_noticed() {
    all(|case| {
        let want = reference(case)?;
        let [w, h] = case.size.map(|n| n as usize);
        let (size, steps) = (want.len() / (w * h), case.tolerance.channel + 1);
        for n in 0..64 {
            let (x, y) = (n * 37 % w, n * 23 % h);
            let mut got = want.clone();
            let at = &mut got[(y * w + x) * size + size / 4 * (n % 4)..][..size / 4];
            if let [byte] = at {
                *byte = if *byte > 127 { *byte - steps as u8 } else { *byte + steps as u8 };
            } else {
                let was = u32::from_le_bytes((&*at).try_into().unwrap());
                let float = f32::from_bits(was);
                let off = match float.is_finite() {
                    _ if case.format == Format::Rgba32Uint => was ^ steps.next_power_of_two(),
                    true => (float + float.abs().max(1.0) * (steps as f32 + 0.1) / 255.0).to_bits(),
                    false => 0,
                };
                at.copy_from_slice(&off.to_le_bytes());
            }
            if compare(case, &got, &want).is_ok() {
                return Err(format!("nobody would notice ({x}, {y})"));
            }
        }
        Ok(())
    });
}

/// Every state has a scene, and `warp/STATES.md` says which.
#[test]
fn the_list_of_states_is_up_to_date() {
    let now = crate::cover::text().unwrap_or_else(|e| panic!("{e}"));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/warp/STATES.md");
    assert!(std::fs::read_to_string(path).unwrap_or_default() == now, "warp/STATES.md is out of date: cargo xtask warp store");
}

fn device() -> Device {
    Device::open(opos_gpu::adapters().last().expect("the software adapter").id).expect("the software GPU")
}

#[test]
#[ignore = "waits: 10"]
fn scenes_against_warp() {
    let device = device();
    let spent = AtomicU64::new(0);
    all(|case| {
        let from = Instant::now();
        let got = run(&device, case).map_err(|e| format!("{e:?}"))?;
        spent.fetch_add(from.elapsed().as_micros() as u64, Relaxed);
        compare(case, &got, &reference(case)?)
    });
    // Seen with `--nocapture`; `gpuscenes.exe` prints the same in OpOS.
    let scenes = cases().len();
    println!("OPOS-METRIC gpu_scenes_native scenes={scenes} us_avg={}", spent.into_inner() / scenes as u64);
}

/// One missing command and one shifted draw of each scene; `cargo xtask
/// warp` tries all of them on WARP.
#[test]
#[ignore = "waits: 10"]
fn wrong_scenes_are_noticed() {
    all(|case| {
        let list = changes(&record(case).map_err(|e| format!("{e:?}"))?.commands);
        let middle = |shifted: bool| {
            let some: Vec<Change> = list.iter().map(|c| c.0).filter(|c| matches!(c, Change::Shifted(_)) == shifted).collect();
            some[some.len() / 2]
        };
        for change in [middle(false), middle(true)] {
            let system = opos_gpu::host::system();
            let back = opos_soft::backend(system.clone(), opos_gpu::adapters().last().unwrap()).map_err(|e| format!("{e:?}"))?;
            let device = Device::over(system, over(back, change));
            let got = run(&device, case).map_err(|e| format!("{change}: {e:?}"))?;
            if compare(case, &got, &reference(case)?).is_ok() {
                return Err(format!("nobody would notice {change}"));
            }
        }
        Ok(())
    });
}
