//! The check `122-our-shaders-on-warp`: every shader of the front's tests
//! (`win/tests/d3d/hlsl`), compiled by us, is taken by WARP and gives there
//! what Microsoft's compiler made of it gives.
//!
//! WARP saw the containers whose checksums are in `data/judged.txt`; the test
//! holds that they are still those we make. After a change of the compiler it
//! has to see them again. In an empty folder, with the SDK's `cl`:
//!
//! ```text
//! cl /O2 /EHsc /std:c++20 <opos>/win/d3d/compiler/windows/warp.cpp d3d11.lib d3d12.lib dxgi.lib d3dcompiler.lib
//! set OPOS_WARP=<the folder>
//! cargo test -p opos-d3d-compiler --release --test warp      writes the containers there
//! warp <opos>/gpu/d3d/dxbc/windows .
//! cargo test -p opos-d3d-compiler --release --test warp      compares, and writes the list
//! ```

#[path = "../../hlsl/tests/common/mod.rs"]
mod common;
#[path = "../../../../gpu/d3d/dxbc/tests/common/mod.rs"]
mod recorded;
#[path = "../../hlsl/tests/common/same.rs"]
mod same;

use common::{Asked, all, folder, profiles, read_packed};
use recorded::record::{Case, cases_of, world_of};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The containers we make, by the names the judge calls them (`cs-flow 5_0`),
/// and the ends of their files' names, which tell it how to run them; none for
/// those it cannot run.
type Made = BTreeMap<String, (Vec<u8>, Option<&'static str>)>;

fn make() -> Made {
    let files = ["shaders", "programs", "layouts"].iter().flat_map(|f| fs::read_dir(folder().join(f)).unwrap()).map(|f| f.unwrap().path());
    let files: Vec<PathBuf> = files.filter(|f| f.extension().is_some_and(|e| e == "hlsl")).collect();
    let made = Mutex::new(Made::new());
    let wrong = all(&files, |file| {
        let text = String::from_utf8_lossy(&fs::read(file).unwrap()).into_owned();
        let says = |word: &str| text.lines().map_while(|l| l.strip_prefix("// ")).any(|l| l.trim() == word);
        let how = match (says("samples 4"), says("inexact")) {
            (true, true) => ".samples4.inexact",
            (true, false) => ".samples4",
            (false, true) => ".inexact",
            (false, false) => "",
        };
        // Direct3D 11 refuses 5.1, and the others say why they cannot run.
        let runs = |profile: &str| !profile.ends_with("5_1") && text.contains("// stage ");
        let mut wrong = String::new();
        for profile in profiles(file) {
            let output = Asked::of(file, &profile).give(opos_hlsl::compile);
            let name = format!("{} {}", file.file_stem().unwrap().to_str().unwrap(), &profile[3..]);
            match output.container {
                Some(bytes) => drop(made.lock().unwrap().insert(name, (bytes, runs(&profile).then_some(how)))),
                None => wrong += &output.messages,
            }
        }
        (!wrong.is_empty()).then_some(wrong)
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    made.into_inner().unwrap()
}

/// What the judge has to look at.
fn write(made: &Made, to: &Path) {
    for (name, (bytes, how)) in made {
        let folder = to.join(if how.is_some() { "run" } else { "only" });
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{name}{}.dxbc", how.unwrap_or_default())), bytes).unwrap();
    }
}

/// What it says.
fn judged(made: &Made, folder: &Path) -> Vec<String> {
    let read = |name: &str| fs::read(folder.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let (start, ours, theirs) = (world_of(&read("world.bin")), cases_of(&read("records.bin")), cases_of(&read_packed("warp")));
    let taken = String::from_utf8(read("taken.txt")).unwrap();
    let taken: BTreeSet<&str> = taken.lines().filter_map(|l| l.strip_prefix("taken ")).collect();
    let ours: BTreeMap<&str, &Case> = ours.iter().map(|c| (&*c.name, c)).collect();
    let all_made: Vec<_> = made.iter().collect();
    all(&all_made, |&(name, (bytes, how))| {
        if !taken.contains(&*format!("{name}{}.dxbc", how.unwrap_or_default())) {
            return Some(format!("{name}: WARP does not take it"));
        }
        if how.is_none() {
            return None;
        }
        let name = name.replacen('-', " ", 1);
        let Some(did) = ours.get(&*name) else { return Some(format!("{name}: it did not run")) };
        let Some(same) = theirs.iter().find(|t| t.name == name) else { return Some(format!("{name}: Microsoft's did not run")) };
        if did.code != *bytes {
            return Some(format!("{name}: another container ran"));
        }
        let mut chunks = start.clone();
        chunks.retain(|k, _| same.chunks.contains_key(k));
        chunks.extend(did.chunks.clone());
        same::compare(&theirs, same, chunks, &start)
    })
}

/// A line for each: its name and the container's own checksum.
fn list(made: &Made) -> String {
    let sum = |bytes: &[u8]| bytes[4..20].iter().map(|b| format!("{b:02x}")).collect::<String>();
    made.iter().map(|(name, (bytes, _))| format!("{name} {}\n", sum(bytes))).collect()
}

/// `122-our-shaders-on-warp`.
#[test]
fn our_shaders_on_warp() {
    let made = make();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/judged.txt");
    if let Some(folder) = std::env::var_os("OPOS_WARP").map(PathBuf::from) {
        if !folder.join("records.bin").exists() {
            return write(&made, &folder);
        }
        let wrong = judged(&made, &folder);
        assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), made.len(), wrong.join("\n"));
        fs::write(&file, list(&made)).unwrap();
    }
    let (seen, now) = (fs::read_to_string(&file).expect("the list"), list(&made));
    let seen: BTreeSet<&str> = seen.lines().collect();
    let new: Vec<&str> = now.lines().filter(|l| !seen.contains(l)).collect();
    assert!(new.is_empty() && seen.len() == made.len(), "WARP has not seen these containers (see above how it does):\n{}", new.join("\n"));
}
